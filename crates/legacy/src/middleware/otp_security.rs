use crate::{errors::AppError, services::OtpTrackingService};
use actix_web::{
    dev::{forward_ready, Service, ServiceRequest, ServiceResponse, Transform},
    Error,
};
use bigdecimal::BigDecimal;
use chrono::Utc;
use futures_util::future::LocalBoxFuture;
use log::{error, warn};
use redis::AsyncCommands;
use std::{
    future::{ready, Ready},
    sync::Arc,
};

pub struct OtpSecurityMiddleware {
    redis_client: Arc<redis::Client>,
    tracking_service: Arc<OtpTrackingService>,
}

impl OtpSecurityMiddleware {
    pub fn new(
        redis_client: Arc<redis::Client>,
        tracking_service: Arc<OtpTrackingService>,
    ) -> Self {
        Self {
            redis_client,
            tracking_service,
        }
    }
}

impl<S, B> Transform<S, ServiceRequest> for OtpSecurityMiddleware
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = Error> + Clone + 'static,
    S::Future: 'static,
    B: 'static,
{
    type Response = ServiceResponse<B>;
    type Error = Error;
    type InitError = ();
    type Transform = OtpSecurityMiddlewareService<S>;
    type Future = Ready<Result<Self::Transform, Self::InitError>>;

    fn new_transform(&self, service: S) -> Self::Future {
        ready(Ok(OtpSecurityMiddlewareService {
            service,
            redis_client: self.redis_client.clone(),
            tracking_service: self.tracking_service.clone(),
        }))
    }
}

pub struct OtpSecurityMiddlewareService<S> {
    service: S,
    redis_client: Arc<redis::Client>,
    tracking_service: Arc<OtpTrackingService>,
}

impl<S, B> Service<ServiceRequest> for OtpSecurityMiddlewareService<S>
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = Error> + Clone + 'static,
    S::Future: 'static,
    B: 'static,
{
    type Response = ServiceResponse<B>;
    type Error = Error;
    type Future = LocalBoxFuture<'static, Result<Self::Response, Self::Error>>;

    forward_ready!(service);

    fn call(&self, mut req: ServiceRequest) -> Self::Future {
        let redis_client = self.redis_client.clone();
        let tracking_service = self.tracking_service.clone();
        let service = self.service.clone();

        Box::pin(async move {
            // Only apply security checks to OTP-related endpoints
            let path = req.path();
            let is_otp_endpoint = path.contains("/auth/onboard-phone")
                || path.contains("/auth/verify-phone")
                || path.contains("/auth/admin")
                || path.contains("/auth/verify-admin");

            if !is_otp_endpoint {
                return service.call(req).await;
            }

            // Get client IP address
            let client_ip = req
                .connection_info()
                .realip_remote_addr()
                .unwrap_or("unknown")
                .to_string();

            // Get phone number or email from request body if available
            let mut identifier = client_ip.clone();
            if let Some(payload) = req
                .extract::<actix_web::web::Json<serde_json::Value>>()
                .await
                .ok()
            {
                if let Some(phone) = payload.get("phone_number").and_then(|v| v.as_str()) {
                    identifier = phone.to_string();
                } else if let Some(email) = payload.get("email").and_then(|v| v.as_str()) {
                    identifier = email.to_string();
                }
            }

            // Check rate limits
            if let Err(error) = check_rate_limits(&redis_client, &client_ip, &identifier).await {
                return Err(error.into());
            }

            // Check for suspicious patterns
            if let Err(error) = check_suspicious_activity(&tracking_service, &identifier).await {
                return Err(error.into());
            }

            // Continue with the request
            service.call(req).await
        })
    }
}

async fn check_rate_limits(
    redis_client: &redis::Client,
    client_ip: &str,
    identifier: &str,
) -> Result<(), AppError> {
    let mut conn = redis_client
        .get_async_connection()
        .await
        .map_err(|e| AppError::RedisError(format!("Failed to get Redis connection: {}", e)))?;

    let now = Utc::now().timestamp();
    let window_start = now - 3600; // 1 hour window

    // Rate limit by IP: 10 requests per hour
    let ip_key = format!("otp_rate_limit:ip:{}", client_ip);
    let ip_count: i32 = conn.zcount(&ip_key, window_start, now).await.unwrap_or(0);

    if ip_count >= 10 {
        warn!("Rate limit exceeded for IP: {}", client_ip);
        return Err(AppError::RateLimitExceededError(
            "Too many OTP requests from this IP address. Please try again later.".to_string(),
        ));
    }

    // Rate limit by identifier (phone/email): 5 requests per hour
    let identifier_key = format!("otp_rate_limit:identifier:{}", identifier);
    let identifier_count: i32 = conn
        .zcount(&identifier_key, window_start, now)
        .await
        .unwrap_or(0);

    if identifier_count >= 5 {
        warn!("Rate limit exceeded for identifier: {}", identifier);
        return Err(AppError::RateLimitExceededError(
            "Too many OTP requests for this phone number/email. Please try again later."
                .to_string(),
        ));
    }

    // Add current request to rate limit counters
    let _: () = conn.zadd(&ip_key, now, now).await.unwrap_or(());
    let _: () = conn.expire(&ip_key, 3600).await.unwrap_or(());
    let _: () = conn.zadd(&identifier_key, now, now).await.unwrap_or(());
    let _: () = conn.expire(&identifier_key, 3600).await.unwrap_or(());

    // Clean up old entries
    let _: () = redis::cmd("ZREMRANGEBYSCORE")
        .arg(&ip_key)
        .arg(0)
        .arg(window_start)
        .query_async(&mut conn)
        .await
        .unwrap_or(());
    let _: () = redis::cmd("ZREMRANGEBYSCORE")
        .arg(&identifier_key)
        .arg(0)
        .arg(window_start)
        .query_async(&mut conn)
        .await
        .unwrap_or(());

    Ok(())
}

async fn check_suspicious_activity(
    tracking_service: &OtpTrackingService,
    _identifier: &str,
) -> Result<(), AppError> {
    // Check for excessive failed attempts in the last 24 hours
    let stats = tracking_service
        .get_usage_stats(Some(1))
        .await
        .map_err(|e| {
            error!("Failed to get usage stats for security check: {}", e);
            AppError::InternalServerError("Security check failed".to_string())
        })?;

    // If there are too many failed attempts, block the request
    if stats.total_failed_attempts > 50 {
        warn!(
            "Suspicious activity detected: {} failed attempts in 24h",
            stats.total_failed_attempts
        );
        return Err(AppError::ForbiddenError(
            "Suspicious activity detected. Please contact support.".to_string(),
        ));
    }

    // Check if success rate is suspiciously low (indicating potential abuse)
    let threshold = "0.1".parse::<BigDecimal>().unwrap_or_default();
    if stats.total_otps_generated > 20 && stats.success_rate < threshold {
        warn!(
            "Low success rate detected: {}% with {} attempts",
            &stats.success_rate, stats.total_otps_generated
        );
        return Err(AppError::ForbiddenError(
            "Unusual usage pattern detected. Please contact support.".to_string(),
        ));
    }

    Ok(())
}

// Helper function to extract request body without consuming it
async fn extract_body_safely(_req: &ServiceRequest) -> Option<serde_json::Value> {
    // This is a simplified version - in practice, you might need to handle this differently
    // to avoid consuming the request body
    None
}

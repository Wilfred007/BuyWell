use std::future::{ready, Ready};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Duration;

use actix_web::{
    dev::{forward_ready, Service, ServiceRequest, ServiceResponse, Transform},
    http::header,
    web, Error as ActixError, HttpMessage,
};
use futures_util::future::LocalBoxFuture;
use governor::{
    clock::DefaultClock, middleware::NoOpMiddleware, state::keyed::DefaultKeyedStateStore, Quota,
    RateLimiter,
};
use log::warn;
use redis::Client as RedisClient;

use crate::errors::AppError;
use crate::middleware::auth::AuthenticatedUser;
use std::num::NonZeroU32;

#[derive(Clone)]
pub struct RateLimitConfig {
    pub requests: u32,
    pub duration_secs: u32,
}

impl RateLimitConfig {
    pub fn new(requests: u32, duration_secs: u32) -> Self {
        if requests == 0 {
            panic!("Requests must be greater than zero");
        }
        if duration_secs == 0 {
            panic!("Duration must be greater than zero");
        }
        Self {
            requests,
            duration_secs,
        }
    }

    pub fn per_minute(requests: u32) -> Self {
        Self::new(requests, 60)
    }
    pub fn per_hour(requests: u32) -> Self {
        Self::new(requests, 3600)
    }
    pub fn per_day(requests: u32) -> Self {
        Self::new(requests, 86400)
    }
}

pub struct RateLimit {
    config: Rc<RateLimitConfig>,
}

impl RateLimit {
    pub fn new(config: RateLimitConfig) -> Self {
        Self {
            config: Rc::new(config),
        }
    }
}

impl<S, B> Transform<S, ServiceRequest> for RateLimit
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = ActixError> + 'static,
    S::Future: 'static,
    B: 'static,
{
    type Response = ServiceResponse<B>;
    type Error = ActixError;
    type Transform = RateLimitMiddleware<S>;
    type InitError = ();
    type Future = Ready<Result<Self::Transform, Self::InitError>>;

    fn new_transform(&self, service: S) -> Self::Future {
        let period = Duration::from_secs(self.config.duration_secs as u64);
        let burst_size = NonZeroU32::new(self.config.requests)
            .expect("Rate limit requests must be greater than zero");
        let quota = Quota::with_period(period)
            .expect("Rate limit period must be non-zero")
            .allow_burst(burst_size);
        let limiter = Arc::new(RateLimiter::keyed(quota));
        ready(Ok(RateLimitMiddleware {
            service: Arc::new(service),
            limiter,
            config: self.config.clone(),
        }))
    }
}

pub struct RateLimitMiddleware<S> {
    service: Arc<S>,
    limiter: Arc<RateLimiter<String, DefaultKeyedStateStore<String>, DefaultClock, NoOpMiddleware>>,
    config: Rc<RateLimitConfig>,
}

impl<S, B> Service<ServiceRequest> for RateLimitMiddleware<S>
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = ActixError> + 'static,
    S::Future: 'static,
    B: 'static,
{
    type Response = ServiceResponse<B>;
    type Error = ActixError;
    type Future = LocalBoxFuture<'static, Result<Self::Response, Self::Error>>;

    forward_ready!(service);

    fn call(&self, req: ServiceRequest) -> Self::Future {
        let user_id = req
            .extensions()
            .get::<AuthenticatedUser>()
            .map(|user| user.user_id.to_string());
        let ip = req
            .connection_info()
            .realip_remote_addr()
            .unwrap_or("unknown")
            .to_string();
        let key = user_id.unwrap_or(ip);

        // Try to get Redis client from application data
        let redis_client = req.app_data::<web::Data<RedisClient>>();

        if let Some(redis_data) = redis_client {
            let redis = redis_data.get_ref();
            let mut conn = match redis.get_connection() {
                Ok(conn) => conn,
                Err(e) => {
                    warn!("Failed to get Redis connection for rate limiting: {}", e);
                    return self.check_in_memory_rate_limit(req, key);
                }
            };
            let redis_key = format!("rate_limit:{}:{}", key, req.path());
            let count: Option<u32> = redis::cmd("GET")
                .arg(&redis_key)
                .query(&mut conn)
                .unwrap_or(None);
            let current_count = count.unwrap_or(0) + 1;

            if current_count > self.config.requests {
                return Box::pin(ready(Err(AppError::RateLimitExceededError(format!(
                    "Rate limit exceeded. Try again in {} seconds",
                    self.config.duration_secs
                ))
                .into())));
            }

            let _: () = redis::cmd("SET")
                .arg(&redis_key)
                .arg(current_count)
                .arg("EX")
                .arg(self.config.duration_secs)
                .query(&mut conn)
                .unwrap_or(());

            let remaining = self.config.requests - current_count;
            let service = Arc::clone(&self.service);
            let config = self.config.clone();
            Box::pin(async move {
                let mut res = service.call(req).await?;
                res.headers_mut().insert(
                    header::HeaderName::from_static("x-ratelimit-limit"),
                    header::HeaderValue::from_str(&config.requests.to_string()).unwrap(),
                );
                res.headers_mut().insert(
                    header::HeaderName::from_static("x-ratelimit-remaining"),
                    header::HeaderValue::from_str(&remaining.to_string()).unwrap(),
                );
                res.headers_mut().insert(
                    header::HeaderName::from_static("x-ratelimit-reset"),
                    header::HeaderValue::from_str(&config.duration_secs.to_string()).unwrap(),
                );
                Ok(res)
            })
        } else {
            self.check_in_memory_rate_limit(req, key)
        }
    }
}

impl<S, B> RateLimitMiddleware<S>
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = ActixError> + 'static,
    S::Future: 'static,
    B: 'static,
{
    fn check_in_memory_rate_limit(
        &self,
        req: ServiceRequest,
        key: String,
    ) -> LocalBoxFuture<'static, Result<ServiceResponse<B>, ActixError>> {
        match self.limiter.check_key(&key) {
            Ok(_) => {
                let service = Arc::clone(&self.service);
                let config = self.config.clone();
                Box::pin(async move {
                    let mut res = service.call(req).await?;
                    res.headers_mut().insert(
                        header::HeaderName::from_static("x-ratelimit-limit"),
                        header::HeaderValue::from_str(&config.requests.to_string()).unwrap(),
                    );
                    let remaining = config.requests.saturating_sub(1);
                    res.headers_mut().insert(
                        header::HeaderName::from_static("x-ratelimit-remaining"),
                        header::HeaderValue::from_str(&remaining.to_string()).unwrap(),
                    );
                    res.headers_mut().insert(
                        header::HeaderName::from_static("x-ratelimit-reset"),
                        header::HeaderValue::from_str(&config.duration_secs.to_string()).unwrap(),
                    );
                    Ok(res)
                })
            }
            Err(_) => Box::pin(ready(Err(AppError::RateLimitExceededError(format!(
                "Rate limit exceeded. Try again in {} seconds",
                self.config.duration_secs
            ))
            .into()))),
        }
    }
}

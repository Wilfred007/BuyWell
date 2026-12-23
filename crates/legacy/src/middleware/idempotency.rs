use std::future::{ready, Ready};
use std::sync::Arc;
use std::time::Duration;

use actix_web::{
    body::BoxBody,
    dev::{forward_ready, Service, ServiceRequest, ServiceResponse, Transform},
    http::StatusCode,
    web, Error as ActixError, HttpMessage, HttpResponse,
};
use futures_util::future::LocalBoxFuture;
use log::warn;
use redis::Client as RedisClient;
use serde::{Deserialize, Serialize};

use crate::errors::AppError;
use crate::middleware::auth::AuthenticatedUser;

const MAX_KEY_LEN: usize = 128;
const LOCK_TTL_SECS: usize = 30;
const RESULT_TTL_SECS: usize = 600;
const LOCK_SENTINEL: &str = "__lock__";
const POLL_INTERVAL_MS: u64 = 200;
const POLL_MAX_ATTEMPTS: u32 = 10; // ~2s

#[derive(Serialize, Deserialize)]
struct CachedResponse {
    status: u16,
    body: String,
}

/// Requires an `Idempotency-Key` header on mutating call-control requests
/// and replays the cached response verbatim for a repeat key from the same
/// user, instead of re-executing the handler. See Phase A call-control spec
/// section 2 — this is what lets native + JS double-deliveries collapse into
/// a single state transition.
#[derive(Clone, Default)]
pub struct IdempotencyMiddleware;

impl IdempotencyMiddleware {
    pub fn new() -> Self {
        Self
    }
}

impl<S> Transform<S, ServiceRequest> for IdempotencyMiddleware
where
    S: Service<ServiceRequest, Response = ServiceResponse<BoxBody>, Error = ActixError> + 'static,
    S::Future: 'static,
{
    type Response = ServiceResponse<BoxBody>;
    type Error = ActixError;
    type Transform = IdempotencyService<S>;
    type InitError = ();
    type Future = Ready<Result<Self::Transform, Self::InitError>>;

    fn new_transform(&self, service: S) -> Self::Future {
        ready(Ok(IdempotencyService {
            service: Arc::new(service),
        }))
    }
}

pub struct IdempotencyService<S> {
    service: Arc<S>,
}

impl<S> Service<ServiceRequest> for IdempotencyService<S>
where
    S: Service<ServiceRequest, Response = ServiceResponse<BoxBody>, Error = ActixError> + 'static,
    S::Future: 'static,
{
    type Response = ServiceResponse<BoxBody>;
    type Error = ActixError;
    type Future = LocalBoxFuture<'static, Result<Self::Response, Self::Error>>;

    forward_ready!(service);

    fn call(&self, req: ServiceRequest) -> Self::Future {
        let key = match req
            .headers()
            .get("Idempotency-Key")
            .and_then(|v| v.to_str().ok())
        {
            None => {
                return Box::pin(ready(Ok(req.into_response(
                    HttpResponse::BadRequest()
                        .json(serde_json::json!({"error": "Idempotency-Key required"})),
                ))));
            }
            Some(k) if k.is_empty() || k.len() > MAX_KEY_LEN => {
                return Box::pin(ready(Ok(req.into_response(
                    HttpResponse::BadRequest().json(serde_json::json!({
                        "error": "Idempotency-Key must be 1-128 characters"
                    })),
                ))));
            }
            Some(k) => k.to_string(),
        };

        let user_id = match req.extensions().get::<AuthenticatedUser>() {
            Some(u) => u.user_id.to_string(),
            None => {
                return Box::pin(ready(Err(AppError::AuthenticationError(
                    "Authentication required".to_string(),
                )
                .into())));
            }
        };

        let redis_data = req.app_data::<web::Data<RedisClient>>().cloned();
        let service = Arc::clone(&self.service);
        let cache_key = format!("idem:{}:{}", user_id, key);

        Box::pin(async move {
            let redis_data = match redis_data {
                Some(r) => r,
                None => {
                    warn!("Idempotency middleware: no Redis app_data configured, executing without cache");
                    return service.call(req).await;
                }
            };

            let mut conn = match redis_data.get_connection() {
                Ok(c) => c,
                Err(e) => {
                    warn!("Idempotency middleware: Redis unavailable ({}), executing without cache", e);
                    return service.call(req).await;
                }
            };

            // Fast path: a final result is already cached for this key.
            if let Some(resp) = try_read_cached(&mut conn, &cache_key) {
                return Ok(req.into_response(resp));
            }

            // Try to claim the key. If another in-flight request already
            // holds it, poll briefly for its result rather than racing it.
            let acquired: bool = redis::cmd("SET")
                .arg(&cache_key)
                .arg(LOCK_SENTINEL)
                .arg("NX")
                .arg("EX")
                .arg(LOCK_TTL_SECS)
                .query::<Option<String>>(&mut conn)
                .map(|v| v.is_some())
                .unwrap_or(false);

            if !acquired {
                for _ in 0..POLL_MAX_ATTEMPTS {
                    tokio::time::sleep(Duration::from_millis(POLL_INTERVAL_MS)).await;
                    if let Some(resp) = try_read_cached(&mut conn, &cache_key) {
                        return Ok(req.into_response(resp));
                    }
                }
                return Ok(req.into_response(
                    HttpResponse::Conflict().json(serde_json::json!({"error": "in flight"})),
                ));
            }

            // We hold the lock: execute the handler once and cache its result.
            let res = service.call(req).await?;
            let (http_req, http_response) = res.into_parts();
            let status = http_response.status();
            let body_bytes = actix_web::body::to_bytes(http_response.into_body())
                .await
                .unwrap_or_default();
            let body_string = String::from_utf8_lossy(&body_bytes).to_string();

            let cached = CachedResponse {
                status: status.as_u16(),
                body: body_string.clone(),
            };
            if let Ok(serialized) = serde_json::to_string(&cached) {
                let _: Result<(), redis::RedisError> = redis::cmd("SET")
                    .arg(&cache_key)
                    .arg(serialized)
                    .arg("EX")
                    .arg(RESULT_TTL_SECS)
                    .query(&mut conn);
            }

            let replayed = HttpResponse::build(status)
                .content_type("application/json")
                .body(body_string);

            Ok(ServiceResponse::new(http_req, replayed))
        })
    }
}

fn try_read_cached(conn: &mut redis::Connection, cache_key: &str) -> Option<HttpResponse> {
    let raw: Option<String> = redis::cmd("GET").arg(cache_key).query(conn).ok().flatten();
    let raw = raw?;
    if raw == LOCK_SENTINEL {
        return None;
    }
    let cached: CachedResponse = serde_json::from_str(&raw).ok()?;
    let status = StatusCode::from_u16(cached.status).ok()?;
    Some(
        HttpResponse::build(status)
            .content_type("application/json")
            .body(cached.body),
    )
}

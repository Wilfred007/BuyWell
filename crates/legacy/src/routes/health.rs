//! Health check routes

use crate::handlers::health;
use crate::middleware::{RateLimit, RateLimitConfig};
use actix_web::web;

/// Configure health check routes
pub fn configure(cfg: &mut web::ServiceConfig) {
    let limit = RateLimitConfig::per_minute(5); // 5 attempts per minute
                                                // let verify_limit = RateLimitConfig::per_minute(3);
    cfg.service(
        web::resource("/health")
            .route(web::get().to(health::health_check))
            .wrap(RateLimit::new(limit.clone())),
    );
}

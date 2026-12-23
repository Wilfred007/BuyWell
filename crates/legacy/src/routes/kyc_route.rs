use crate::config::Config;
use crate::handlers;
use crate::middleware::{Authentication, RateLimit, RateLimitConfig};
use actix_web::web;

pub fn configure(cfg: &mut web::ServiceConfig) {
    let app_config = Config::from_env();

    // Define rate limit configurations for KYC endpoints
    // Stricter limits for BVN verification (sensitive operation)
    let bvn_verify_limit = RateLimitConfig::per_minute(3); // 3 attempts per minute

    // Less strict limits for status checks
    let status_check_limit = RateLimitConfig::per_minute(10); // 10 attempts per minute

    cfg.service(
        web::scope("/kyc")
            .route(
                "/bvn/verify",
                web::post()
                    .to(handlers::kyc_handler::verify_bvn)
                    .wrap(Authentication::user(app_config.clone()))
                    .wrap(RateLimit::new(bvn_verify_limit)),
            )
            .route(
                "/status",
                web::get()
                    .to(handlers::kyc_handler::check_kyc_status)
                    .wrap(Authentication::user(app_config.clone()))
                    .wrap(RateLimit::new(status_check_limit)),
            ),
    );
}

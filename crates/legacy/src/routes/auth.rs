use crate::handlers::auth::{
    admin_login, admin_verify_otp, logout, user_request_otp, user_verify_otp,
};
use crate::middleware::{RateLimit, RateLimitConfig};
use actix_web::web;

pub fn configure(cfg: &mut web::ServiceConfig) {
    // Define rate limit configurations
    let login_limit = RateLimitConfig::per_minute(50); // 5 attempts per minute
    let verify_limit = RateLimitConfig::per_minute(50); // 3 attempts per minute

    // Configure authentication routes
    cfg.service(
        web::scope("/auth")
            .route(
                "/onboard-phone",
                web::post()
                    .to(user_request_otp)
                    .wrap(RateLimit::new(login_limit.clone())),
            )
            .route(
                "/initiate-auth",
                web::post()
                    .to(user_request_otp)
                    .wrap(RateLimit::new(login_limit.clone())),
            )
            .route(
                "/verify-phone",
                web::post()
                    .to(user_verify_otp)
                    .wrap(RateLimit::new(verify_limit.clone())),
            )
            .route(
                "/admin/login",
                web::post()
                    .to(admin_login)
                    .wrap(RateLimit::new(login_limit.clone())),
            )
            .route(
                "/admin/verify-otp",
                web::post()
                    .to(admin_verify_otp)
                    .wrap(RateLimit::new(verify_limit.clone())),
            )
            .route("/logout", web::post().to(logout)),
    );
}

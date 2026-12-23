use actix_web::web;

use crate::{config::Config, handlers::otp_analytics_handler, middleware::auth::Authentication};

pub fn configure_otp_analytics_routes(cfg: &mut web::ServiceConfig) {
    let app_config = Config::from_env();

    cfg.service(
        web::scope("/otp-analytics")
            .wrap(Authentication::admin(app_config.clone())) // Require admin authentication for all analytics endpoints
            .route(
                "/stats",
                web::get().to(otp_analytics_handler::get_otp_usage_stats),
            )
            .route(
                "/analytics",
                web::get().to(otp_analytics_handler::get_analytics_by_type),
            )
            .route(
                "/code-usage",
                web::get().to(otp_analytics_handler::get_code_usage),
            )
            .route(
                "/user-history",
                web::get().to(otp_analytics_handler::get_user_otp_history),
            )
            .route(
                "/reset-code-usage",
                web::post().to(otp_analytics_handler::reset_code_usage),
            )
            .route(
                "/default-codes",
                web::get().to(otp_analytics_handler::get_default_codes_usage),
            )
            .route(
                "/check-blocked/{otp_id}",
                web::get().to(otp_analytics_handler::check_otp_blocked),
            )
            .route(
                "/dashboard",
                web::get().to(otp_analytics_handler::get_dashboard_analytics),
            ),
    );
}

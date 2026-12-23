use crate::config::Config;
use crate::handlers;
use crate::middleware::Authentication;
use actix_web::web;

pub fn configure(cfg: &mut web::ServiceConfig) {
    let app_config = Config::from_env();

    cfg.service(
        web::scope("/audit")
            .route(
                "/stores/{store_id}/logs",
                web::get()
                    .to(handlers::audit_handler::get_store_audit_logs)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/user/logs",
                web::get()
                    .to(handlers::audit_handler::get_user_audit_logs)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/stores/{store_id}/export",
                web::get()
                    .to(handlers::audit_handler::export_audit_logs)
                    .wrap(Authentication::user(app_config.clone())),
            ),
    );
}

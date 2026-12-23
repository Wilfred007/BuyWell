use crate::handlers::notification_settings_handler as handler;
use actix_web::web;

/// Configure notification settings routes
pub fn configure(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::scope("/notifications/settings")
            .route("", web::get().to(handler::get_notification_settings))
            .route("", web::patch().to(handler::update_notification_settings)),
    );
}

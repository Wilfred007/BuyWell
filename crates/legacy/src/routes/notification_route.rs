use crate::config::Config;
use crate::handlers;
use crate::middleware::Authentication;
use actix_web::web;

pub fn configure(cfg: &mut web::ServiceConfig) {
    let app_config = Config::from_env();

    cfg.service(
        web::scope("/notifications")
            .route(
                "",
                web::get()
                    .to(handlers::notification_handler::get_notifications)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/{notification_id}/read",
                web::patch()
                    .to(handlers::notification_handler::mark_notification_read)
                    .wrap(Authentication::user(app_config.clone())),
            ),
    );
}

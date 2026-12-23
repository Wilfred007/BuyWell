use crate::config::Config;
use crate::handlers::contact_handler;
use crate::middleware::Authentication;
use actix_web::web;

pub fn configure(cfg: &mut web::ServiceConfig) {
    let app_config = Config::from_env();

    cfg.service(
        web::scope("/contacts")
            // Sync contacts (upload and match)
            .route(
                "/sync",
                web::post()
                    .to(contact_handler::sync_contacts)
                    .wrap(Authentication::user(app_config.clone())),
            )
            // Check single contact
            .route(
                "/check",
                web::post()
                    .to(contact_handler::check_contact)
                    .wrap(Authentication::user(app_config.clone())),
            )
            // Get contact privacy settings
            .route(
                "/settings",
                web::get()
                    .to(contact_handler::get_contact_settings)
                    .wrap(Authentication::user(app_config.clone())),
            )
            // Update contact privacy settings
            .route(
                "/settings",
                web::put()
                    .to(contact_handler::update_contact_settings)
                    .wrap(Authentication::user(app_config.clone())),
            ),
    );
}

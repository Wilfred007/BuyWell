use crate::{config::Config, handlers::call_settings_handler, middleware::auth::Authentication};
use actix_web::web;

pub fn configure(cfg: &mut web::ServiceConfig) {
    // Retrieve config to pass to middleware factory
    let app_config = Config::from_env();

    cfg.service(
        web::scope("/call-settings")
            .route(
                "",
                web::get()
                    .to(call_settings_handler::get_call_settings)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "",
                web::put()
                    .to(call_settings_handler::update_call_settings)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/schedule-slots",
                web::get()
                    .to(call_settings_handler::get_schedule_slots)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/mute",
                web::put()
                    .to(call_settings_handler::toggle_call_mute)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/routing",
                web::get()
                    .to(call_settings_handler::get_call_routing_settings)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/routing",
                web::put()
                    .to(call_settings_handler::update_call_routing_settings)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/routing/add",
                web::post()
                    .to(call_settings_handler::add_call_routing_rule)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/routing",
                web::delete()
                    .to(call_settings_handler::delete_call_routing_rule)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/queue",
                web::get()
                    .to(call_settings_handler::get_store_queue)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/queue",
                web::delete()
                    .to(call_settings_handler::cancel_queued_call)
                    .wrap(Authentication::user(app_config.clone())),
            ),
    );
}

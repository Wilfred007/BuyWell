use crate::config::Config;
use crate::handlers::contact_group_handler;
use crate::middleware::Authentication;
use actix_web::web;

pub fn configure(cfg: &mut web::ServiceConfig) {
    let app_config = Config::from_env();

    cfg.service(
        web::scope("/contact-groups")
            .route(
                "",
                web::post()
                    .to(contact_group_handler::create_group)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "",
                web::get()
                    .to(contact_group_handler::list_user_groups)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/grouped-contacts",
                web::get()
                    .to(contact_group_handler::get_grouped_contacts)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/{id}/members",
                web::post()
                    .to(contact_group_handler::add_members)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/{id}/messages",
                web::post()
                    .to(contact_group_handler::send_group_message)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/{id}/messages",
                web::get()
                    .to(contact_group_handler::get_group_messages)
                    .wrap(Authentication::user(app_config.clone())),
            ),
    );
}

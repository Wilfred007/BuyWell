use crate::config::Config;
use crate::handlers::group_handler;
use crate::middleware::Authentication;
use actix_web::web;

pub fn configure(cfg: &mut web::ServiceConfig) {
    let app_config = Config::from_env();

    cfg.service(
        web::scope("/groups")
            .route("", web::post().to(group_handler::create_group))
            .wrap(Authentication::user(app_config.clone()))
            .route("", web::get().to(group_handler::list_groups))
            .wrap(Authentication::user(app_config.clone()))
            .route("/brief", web::get().to(group_handler::get_all_groups_brief))
            .wrap(Authentication::user(app_config.clone()))
            .route("/{id}", web::get().to(group_handler::get_group))
            .wrap(Authentication::user(app_config.clone()))
            .route("/{id}", web::put().to(group_handler::update_group))
            .wrap(Authentication::user(app_config.clone()))
            .route("/{id}", web::delete().to(group_handler::delete_group))
            .wrap(Authentication::user(app_config.clone())),
    );
}

use crate::config::Config;
use crate::handlers::permission_handler;
use crate::middleware::Authentication;
use actix_web::web;

pub fn configure(cfg: &mut web::ServiceConfig) {
    let app_config = Config::from_env();

    cfg.service(
        web::scope("/permissions")
            .route(
                "/user",
                web::get()
                    .to(permission_handler::get_user_permissions)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/check",
                web::get()
                    .to(permission_handler::check_permission)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/defaults",
                web::get().to(permission_handler::get_default_permissions),
            )
            .route(
                "/cache",
                web::delete()
                    .to(permission_handler::clear_permission_cache)
                    .wrap(Authentication::user(app_config.clone())),
            ),
    );
}

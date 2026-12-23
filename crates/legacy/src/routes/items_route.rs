use crate::config::Config;
use crate::handlers::items_handler;
use crate::middleware::Authentication;
use actix_web::web;

pub fn configure(cfg: &mut web::ServiceConfig) {
    let app_config = Config::from_env();

    cfg.service(
        web::scope("/items").route(
            "",
            web::get()
                .to(items_handler::get_store_items)
                .wrap(Authentication::user(app_config.clone())),
        ),
    );
}

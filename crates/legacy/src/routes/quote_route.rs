use crate::config::Config;
use crate::handlers;
use crate::middleware::auth::Authentication;
use actix_web::web;

pub fn configure_quote_routes(cfg: &mut web::ServiceConfig, app_config: Config) {
    cfg.service(
        web::scope("/quotes")
            .route(
                "",
                web::post()
                    .to(handlers::quote_handler::submit_quote)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "",
                web::get()
                    .to(handlers::quote_handler::get_active_quotes)
                    .wrap(Authentication::user(app_config.clone())),
            ),
    );
}

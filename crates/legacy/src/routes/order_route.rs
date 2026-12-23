use crate::config::Config;
use crate::handlers::order_handler;
use crate::middleware::Authentication;
use actix_web::web;

pub fn configure(cfg: &mut web::ServiceConfig) {
    let app_config = Config::from_env();

    cfg.service(
        web::scope("/orders")
            .route(
                "/share",
                web::post()
                    .to(order_handler::share_orders)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/{order_id}",
                web::get()
                    .to(order_handler::get_order_by_id)
                    .wrap(Authentication::user(app_config.clone())),
            ),
    );
}

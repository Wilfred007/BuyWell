use crate::config::Config;
use crate::handlers::cart_handler;
use crate::middleware::auth::Authentication;
use actix_web::web;

pub fn configure_cart_routes(cfg: &mut web::ServiceConfig, config: Config) {
    let auth = Authentication::user(config.clone());
    cfg.service(
        web::scope("/cart")
            .wrap(auth) // Require authentication
            .route("/add/{store_id}", web::post().to(cart_handler::add_to_cart))
            .route("/add-service/{store_id}", web::post().to(cart_handler::add_service_to_cart))
            .route("", web::get().to(cart_handler::get_cart))
            .route(
                "/items/{item_id}",
                web::put().to(cart_handler::update_cart_item),
            )
            .route(
                "/items/{item_id}",
                web::delete().to(cart_handler::remove_cart_item),
            )
            .route("/clear", web::delete().to(cart_handler::clear_cart))
            .route(
                "/checkout/{store_id}",
                web::post().to(cart_handler::checkout_cart),
            )
            .route(
                "/quotes/{item_id}",
                web::get().to(cart_handler::get_service_quote),
            )
            .route(
                "/vendor/{store_id}/{customer_id}",
                web::get().to(cart_handler::get_customer_cart_for_vendor),
            ),
    );
}

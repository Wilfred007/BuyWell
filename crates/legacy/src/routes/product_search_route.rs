use crate::handlers::product_search_handler;
use actix_web::web;

/// Configure product search routes
pub fn configure(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::scope("/search")
            .route(
                "/products",
                web::get().to(product_search_handler::search_products),
            )
            .route(
                "/products/by-image",
                web::post().to(product_search_handler::search_by_image),
            )
            .route(
                "/products/enhanced",
                web::get().to(product_search_handler::search_by_text),
            ),
    );
}

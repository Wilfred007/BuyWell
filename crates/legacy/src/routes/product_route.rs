use crate::config::Config;
use crate::handlers::product_handler;
use crate::handlers::product_like_handler;
use crate::middleware::auth::Authentication;
use actix_web::web;

pub fn configure(cfg: &mut web::ServiceConfig, config: Config) {
    let auth = Authentication::user(config.clone());

    cfg.service(
        web::scope("/products")
            // Public routes
            .route(
                "/categories",
                web::get().to(product_handler::get_categories),
            )
            // Product like routes (must come before /{id} to avoid conflicts)
            .route(
                "/{product_id}/like",
                web::post()
                    .to(product_like_handler::toggle_product_like)
                    .wrap(Authentication::user(config.clone())),
            )
            .route(
                "/{product_id}/like/status",
                web::get()
                    .to(product_like_handler::check_product_like_status)
                    .wrap(Authentication::user(config.clone())),
            )
            .route(
                "/{product_id}/like/stats",
                web::get().to(product_like_handler::get_product_like_stats),
            )
            .route(
                "/{product_id}/likers",
                web::get()
                    .to(product_like_handler::get_product_likers)
                    .wrap(Authentication::admin(config.clone())),
            )
            // User liked products routes (must come before /{id} to avoid conflicts)
            .route(
                "/liked",
                web::get()
                    .to(product_like_handler::get_liked_products)
                    .wrap(Authentication::user(config.clone())),
            )
            .route(
                "/like-status",
                web::get()
                    .to(product_like_handler::get_products_like_status)
                    .wrap(Authentication::user(config.clone())),
            )
            .route("/{id}", web::get().to(product_handler::get_product))
            // Protected routes (require authentication)
            .service(
                web::scope("")
                    .wrap(auth.clone())
                    // .route("", web::post().to(product_handler::create_product))
                    .route(
                        "",
                        web::post().to(product_handler::create_product_with_images),
                    )
                    .route("", web::get().to(product_handler::get_store_products))
                    .route("/{id}", web::put().to(product_handler::update_product))
                    .route("/{id}", web::delete().to(product_handler::delete_product))
                    .route(
                        "/{id}/images",
                        web::delete().to(product_handler::remove_product_images),
                    ),
            )
            // User category management routes
            .route(
                "/categories",
                web::post()
                    .to(product_handler::create_user_category)
                    .wrap(auth.clone()),
            )
            .route(
                "/user/categories",
                web::get()
                    .to(product_handler::get_user_categories)
                    .wrap(auth.clone()),
            )
            // Custom Product Category Routes
            .route(
                "/stores/{store_id}/categories",
                web::get().to(product_handler::get_store_available_categories),
            )
            .route(
                "/stores/{store_id}/categories",
                web::post()
                    .to(product_handler::create_custom_category)
                    .wrap(Authentication::user(config.clone())),
            )
            .route(
                "/stores/{store_id}/categories/{category_id}",
                web::put()
                    .to(product_handler::update_custom_category)
                    .wrap(Authentication::user(config.clone())),
            )
            .route(
                "/stores/{store_id}/categories/{category_id}",
                web::delete()
                    .to(product_handler::delete_custom_category)
                    .wrap(Authentication::user(config.clone())),
            )
            .route(
                "/stores/{store_id}/categories/{category_id}/products",
                web::get().to(product_handler::get_products_by_store_category),
            ),
    );
}

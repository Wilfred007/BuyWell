use crate::config::Config;
use crate::handlers::keyword_handler;
use crate::middleware::Authentication;
use actix_web::web;

pub fn configure(cfg: &mut web::ServiceConfig) {
    let app_config = Config::from_env();

    // Public keyword routes - singular form
    cfg.service(
        web::scope("/keyword")
            // POST /v1/keyword/{keyword_id}/favourite - Toggle keyword favourite
            .route(
                "/{keyword_id}/favourite",
                web::post()
                    .to(keyword_handler::toggle_keyword_favourite)
                    .wrap(Authentication::user(app_config.clone())),
            )
            // GET /v1/keyword/{keyword_id}/favourite-status - Get keyword favourite status
            .route(
                "/{keyword_id}/favourite-status",
                web::get()
                    .to(keyword_handler::get_keyword_favourite_status)
                    .wrap(Authentication::user(app_config.clone())),
            ),
    );

    // Public keyword routes
    cfg.service(
        web::scope("/keywords")
            // GET /v1/keywords - List all keywords with optional filtering
            .route("", web::get().to(keyword_handler::get_keywords))
            // POST /v1/keywords/suggest - Suggest a new keyword (authenticated)
            .route(
                "/suggest",
                web::post()
                    .to(keyword_handler::suggest_keyword)
                    .wrap(Authentication::user(app_config.clone())),
            )
            // GET /v1/keywords/{keyword_id} - Get keyword details by ID
            .route(
                "/{keyword_id}",
                web::get().to(keyword_handler::get_keyword_by_id),
            )
            // GET /v1/keywords/{keyword_id}/products - Get paginated products for keyword
            .route(
                "/{keyword_id}/products",
                web::get().to(keyword_handler::get_keyword_products),
            )
            // GET /v1/keywords/{keyword_id}/services - Get paginated services for keyword
            .route(
                "/{keyword_id}/services",
                web::get().to(keyword_handler::get_keyword_services),
            )
            // GET /v1/keywords/{keyword_id}/reviews - Get paginated reviews for keyword
            .route(
                "/{keyword_id}/reviews",
                web::get().to(keyword_handler::get_keyword_reviews),
            )
            // POST /v1/keywords/{keyword_id}/track-click - Track keyword click for analytics
            .route(
                "/{keyword_id}/track-click",
                web::post().to(keyword_handler::track_keyword_click),
            )
            // GET /v1/keywords/search/stores - Search stores by keyword with geographic filtering
            .route(
                "/search/stores",
                web::get().to(keyword_handler::search_stores_by_keyword_geo),
            )
            // GET /v1/keywords/search/products - Search products by keyword with geographic filtering
            .route(
                "/search/products",
                web::get().to(keyword_handler::search_products_by_keyword_geo),
            )
            // GET /v1/keywords/popular - Get popular keywords from TypeSense aggregation
            .route(
                "/popular",
                web::get().to(keyword_handler::get_popular_keywords),
            ),
    );

    // Admin keyword management routes - integrated into existing admin scope
    cfg.service(
        web::scope("/admin-keywords")
            // Keyword CRUD operations
            // POST /v1/admin-keywords - Create new keyword
            .route(
                "",
                web::post()
                    .to(keyword_handler::create_keyword)
                    .wrap(Authentication::admin(app_config.clone())),
            )
            // POST /v1/admin-keywords/bulk - Create multiple keywords
            .route(
                "/bulk",
                web::post()
                    .to(keyword_handler::create_keywords_bulk)
                    .wrap(Authentication::admin(app_config.clone())),
            )
            // POST /v1/admin-keywords/upload - Upload keyword with image
            .route(
                "/upload",
                web::post()
                    .to(keyword_handler::upload_keyword_with_image)
                    .wrap(Authentication::admin(app_config.clone())),
            )
            // GET /v1/admin-keywords/categories - Get all store categories with keywords
            .route(
                "/categories",
                web::get()
                    .to(keyword_handler::get_store_categories_with_keywords)
                    .wrap(Authentication::admin(app_config.clone())),
            )
            // GET /v1/admin-keywords/list - Get all keywords (must come before /{keyword_id})
            .route(
                "/list",
                web::get()
                    .to(keyword_handler::get_all_keywords)
                    .wrap(Authentication::admin(app_config.clone())),
            )
            // PUT /v1/admin-keywords/{keyword_id} - Update keyword
            .route(
                "/{keyword_id}",
                web::put()
                    .to(keyword_handler::update_keyword)
                    .wrap(Authentication::admin(app_config.clone())),
            )
            // PUT /v1/admin-keywords/{keyword_id}/upload - Update keyword with image
            .route(
                "/{keyword_id}/upload",
                web::put()
                    .to(keyword_handler::update_keyword_with_image)
                    .wrap(Authentication::admin(app_config.clone())),
            )
            // DELETE /v1/admin-keywords/{keyword_id} - Delete keyword
            .route(
                "/{keyword_id}",
                web::delete()
                    .to(keyword_handler::delete_keyword)
                    .wrap(Authentication::admin(app_config.clone())),
            ),
    );

    // Store-keyword management routes
    cfg.service(
        web::scope("/admin-stores")
            // POST /v1/admin-stores/{store_id}/keywords/{keyword_id} - Assign keyword to store
            .route(
                "/{store_id}/keywords/{keyword_id}",
                web::post()
                    .to(keyword_handler::assign_keyword_to_store)
                    .wrap(Authentication::admin(app_config.clone())),
            )
            // DELETE /v1/admin-stores/{store_id}/keywords/{keyword_id} - Remove keyword from store
            .route(
                "/{store_id}/keywords/{keyword_id}",
                web::delete()
                    .to(keyword_handler::remove_keyword_from_store)
                    .wrap(Authentication::admin(app_config.clone())),
            )
            // GET /v1/admin-stores/{store_id}/keywords - Get store keywords
            .route(
                "/{store_id}/keywords",
                web::get()
                    .to(keyword_handler::get_store_keywords)
                    .wrap(Authentication::admin(app_config.clone())),
            ),
    );

    // Product-keyword management routes
    cfg.service(
        web::scope("/admin-products")
            // POST /v1/admin-products/{product_id}/keywords/{keyword_id} - Assign keyword to product
            .route(
                "/{product_id}/keywords/{keyword_id}",
                web::post()
                    .to(keyword_handler::assign_keyword_to_product)
                    .wrap(Authentication::admin(app_config.clone())),
            )
            // DELETE /v1/admin-products/{product_id}/keywords/{keyword_id} - Remove keyword from product
            .route(
                "/{product_id}/keywords/{keyword_id}",
                web::delete()
                    .to(keyword_handler::remove_keyword_from_product)
                    .wrap(Authentication::admin(app_config.clone())),
            )
            // GET /v1/admin-products/{product_id}/keywords - Get product keywords
            .route(
                "/{product_id}/keywords",
                web::get()
                    .to(keyword_handler::get_product_keywords)
                    .wrap(Authentication::admin(app_config.clone())),
            ),
    );

    // User favourites list routes
    cfg.service(
        web::scope("/user/favourite")
            // GET /v1/user/favourite/keywords - Get user's favourited keywords
            .route(
                "/keywords",
                web::get()
                    .to(keyword_handler::get_user_favourite_keywords)
                    .wrap(Authentication::user(app_config.clone())),
            )
            // GET /v1/user/favourite/categories - Get user's favourited categories
            .route(
                "/categories",
                web::get()
                    .to(keyword_handler::get_user_favourite_categories)
                    .wrap(Authentication::user(app_config.clone())),
            ),
    );
}

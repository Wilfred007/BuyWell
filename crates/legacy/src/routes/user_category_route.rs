use crate::config::Config;
use crate::handlers;
use crate::middleware::Authentication;
use actix_web::web;

pub fn configure(cfg: &mut web::ServiceConfig) {
    let app_config = Config::from_env();

    cfg.service(
        web::scope("/user-categories")
            // Create a new personal category
            .route(
                "",
                web::post()
                    .to(handlers::user_category_handler::create_user_category)
                    .wrap(Authentication::user(app_config.clone())),
            )
            // Get all personal categories for the authenticated user
            .route(
                "",
                web::get()
                    .to(handlers::user_category_handler::get_user_categories)
                    .wrap(Authentication::user(app_config.clone())),
            )
            // Get assignable categories (both system and user categories)
            .route(
                "/assignable",
                web::get()
                    .to(handlers::user_category_handler::get_assignable_categories)
                    .wrap(Authentication::user(app_config.clone())),
            )
            // Get a specific personal category by ID
            .route(
                "/{category_id}",
                web::get()
                    .to(handlers::user_category_handler::get_user_category_by_id)
                    .wrap(Authentication::user(app_config.clone())),
            )
            // Update a personal category
            .route(
                "/{category_id}",
                web::put()
                    .to(handlers::user_category_handler::update_user_category)
                    .wrap(Authentication::user(app_config.clone())),
            )
            // Delete a personal category
            .route(
                "/{category_id}",
                web::delete()
                    .to(handlers::user_category_handler::delete_user_category)
                    .wrap(Authentication::user(app_config.clone())),
            ),
    );

    // Category favourite routes - singular form
    cfg.service(
        web::scope("/category")
            // POST /v1/category/{category_id}/favourite - Toggle category favourite
            .route(
                "/{category_id}/favourite",
                web::post()
                    .to(handlers::keyword_handler::toggle_category_favourite)
                    .wrap(Authentication::user(app_config.clone())),
            )
            // GET /v1/category/{category_id}/favourite-status - Get category favourite status
            .route(
                "/{category_id}/favourite-status",
                web::get()
                    .to(handlers::keyword_handler::get_category_favourite_status)
                    .wrap(Authentication::user(app_config.clone())),
            ),
    );

    // User favourites list routes
    cfg.service(
        web::scope("/user/favourite")
            // GET /v1/user/favourite/keywords - Get user's favourited keywords
            .route(
                "/keywords",
                web::get()
                    .to(handlers::keyword_handler::get_user_favourite_keywords)
                    .wrap(Authentication::user(app_config.clone())),
            )
            // GET /v1/user/favourite/categories - Get user's favourited categories
            .route(
                "/categories",
                web::get()
                    .to(handlers::keyword_handler::get_user_favourite_categories)
                    .wrap(Authentication::user(app_config.clone())),
            ),
    );
}

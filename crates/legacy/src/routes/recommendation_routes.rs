use crate::handlers::recommendation_handler;
use actix_web::web;

pub fn configure_recommendation_routes(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::scope("/recommendations")
            // Public vendor recommendation endpoints
            .route(
                "/vendors/labels",
                web::get().to(recommendation_handler::get_top_vendors_by_labels),
            )
            .route(
                "/vendors/nearby",
                web::get().to(recommendation_handler::get_vendors_near_you),
            )
            .route(
                "/vendors/under-price",
                web::get().to(recommendation_handler::get_vendors_under_price),
            )
            .route(
                "/vendors/new-arrivals",
                web::get().to(recommendation_handler::get_vendors_with_new_arrivals),
            )
            .route(
                "/vendors/trending",
                web::get().to(recommendation_handler::get_trending_vendors),
            )
            .route(
                "/vendors/flash-sales",
                web::get().to(recommendation_handler::get_vendors_with_flash_sales),
            )
            .route(
                "/vendors/fast-selling",
                web::get().to(recommendation_handler::get_vendors_with_fast_selling),
            )
            .route(
                "/vendors/spotlight",
                web::get().to(recommendation_handler::get_todays_spotlight),
            )
            // User-specific recommendation endpoints (require authentication)
            .route(
                "/users/{user_id}/personalized",
                web::get().to(recommendation_handler::get_personalized_vendor_recommendations),
            )
            .route(
                "/users/{user_id}/buy-again",
                web::get().to(recommendation_handler::get_buy_again_vendors),
            ),
    );
}

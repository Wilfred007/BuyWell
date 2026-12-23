use crate::handlers::vendor_analytics_handler;
use actix_web::web;

pub fn configure(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::scope("/analytics")
            .route(
                "/summary/{store_id}",
                web::get().to(vendor_analytics_handler::get_summary),
            )
            .route(
                "/revenue/{store_id}",
                web::get().to(vendor_analytics_handler::get_revenue_chart),
            )
            .route(
                "/orders/{store_id}",
                web::get().to(vendor_analytics_handler::get_orders_chart),
            )
            .route(
                "/calls/{store_id}",
                web::get().to(vendor_analytics_handler::get_calls_chart),
            )
            .route(
                "/ratings/{store_id}",
                web::get().to(vendor_analytics_handler::get_ratings_distribution),
            ),
    );
}

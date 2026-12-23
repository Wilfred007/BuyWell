use crate::handlers::region_handler;
use actix_web::web;

pub fn configure_region_routes(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::scope("/regions")
            // Unified endpoint - all data fetching through query parameters
            .route("", web::get().to(region_handler::get_regions_data)),
    );
}

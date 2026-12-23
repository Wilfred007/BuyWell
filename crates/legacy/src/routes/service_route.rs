use crate::config::Config;
use crate::handlers::service_handler;
use crate::middleware::Authentication;
use actix_web::web;

pub fn configure_service_routes(cfg: &mut web::ServiceConfig) {
    let app_config = Config::from_env();

    cfg.service(
        web::scope("/services")
            // Get store services (with optional filtering)
            .route(
                "",
                web::get()
                    .to(service_handler::get_store_services)
                    .wrap(Authentication::user(app_config.clone())),
            )
            // Create service with images
            .route(
                "",
                web::post()
                    .to(service_handler::create_service_with_images)
                    .wrap(Authentication::user(app_config.clone())),
            )
            // Get specific service by ID
            .route("/{service_id}", web::get().to(service_handler::get_service))
            // Update service
            .route(
                "/{service_id}",
                web::put()
                    .to(service_handler::update_service)
                    .wrap(Authentication::user(app_config.clone())),
            )
            // Delete service
            .route(
                "/{service_id}",
                web::delete()
                    .to(service_handler::delete_service)
                    .wrap(Authentication::user(app_config.clone())),
            )
            // Remove service images
            .route(
                "/{service_id}/images",
                web::delete()
                    .to(service_handler::remove_service_images)
                    .wrap(Authentication::user(app_config.clone())),
            )
            // Search services by category
            .route(
                "/category/{category_id}",
                web::get().to(service_handler::search_services_by_category),
            ),
    )
    .service(
        web::scope("/service-categories")
            // Get all service categories
            .route("", web::get().to(service_handler::get_categories)),
    );
}

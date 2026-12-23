use crate::config::Config;
use crate::handlers::admin_label_handler;
use crate::middleware::Authentication;
use actix_web::web;

pub fn configure_admin_label_routes(cfg: &mut web::ServiceConfig) {
    let app_config = Config::from_env();

    cfg.service(
        web::scope("/labels")
            // Label CRUD operations
            .route(
                "",
                web::post()
                    .to(admin_label_handler::create_label)
                    .wrap(Authentication::admin(app_config.clone())),
            )
            .route(
                "",
                web::get()
                    .to(admin_label_handler::get_labels)
                    .wrap(Authentication::admin(app_config.clone())),
            )
            .route(
                "/search",
                web::get()
                    .to(admin_label_handler::search_labels)
                    .wrap(Authentication::admin(app_config.clone())),
            )
            .route(
                "/{label_id}",
                web::get()
                    .to(admin_label_handler::get_label_by_id)
                    .wrap(Authentication::admin(app_config.clone())),
            )
            .route(
                "/{label_id}",
                web::delete()
                    .to(admin_label_handler::delete_label)
                    .wrap(Authentication::admin(app_config.clone())),
            )
            // Label performance and statistics
            .route(
                "/stats",
                web::get()
                    .to(admin_label_handler::get_label_usage_stats)
                    .wrap(Authentication::admin(app_config.clone())),
            )
            .route(
                "/{label_id}/performance",
                web::get()
                    .to(admin_label_handler::get_label_performance)
                    .wrap(Authentication::admin(app_config.clone())),
            )
            .route(
                "/text/{label_text}/stores",
                web::get()
                    .to(admin_label_handler::get_stores_by_label)
                    .wrap(Authentication::admin(app_config.clone())),
            )
            // Store label management
            .route(
                "/stores/{store_id}",
                web::post()
                    .to(admin_label_handler::assign_labels_to_store)
                    .wrap(Authentication::admin(app_config.clone())),
            )
            .route(
                "/stores/{store_id}",
                web::get()
                    .to(admin_label_handler::get_store_labels)
                    .wrap(Authentication::admin(app_config.clone())),
            )
            .route(
                "/stores/{store_id}/{label_id}",
                web::delete()
                    .to(admin_label_handler::remove_store_label)
                    .wrap(Authentication::admin(app_config.clone())),
            )
            // Bulk operations
            .route(
                "/sync/typesense",
                web::post()
                    .to(admin_label_handler::sync_all_stores_to_typesense)
                    .wrap(Authentication::admin(app_config.clone())),
            )
            .route(
                "/sync/store-documents",
                web::post()
                    .to(admin_label_handler::sync_store_documents_to_typesense)
                    .wrap(Authentication::admin(app_config.clone())),
            )
            // Test endpoint to manually trigger automatic label assignment
            .route(
                "/trigger-automatic-assignment",
                web::post()
                    .to(admin_label_handler::trigger_automatic_label_assignment)
                    .wrap(Authentication::admin(app_config.clone())),
            ),
    );
}

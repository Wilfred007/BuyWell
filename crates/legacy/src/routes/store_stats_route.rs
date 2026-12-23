use crate::config::Config;
use crate::handlers::store_stats_handler;
use crate::middleware::auth::Authentication;
use actix_web::web;

/// Configure store statistics routes
pub fn configure(cfg: &mut web::ServiceConfig, config: Config) {
    let auth = Authentication::user(config.clone());

    cfg.service(
        web::scope("/store-stats")
            // Protected routes (require authentication)
            .wrap(auth)
            .route("", web::get().to(store_stats_handler::get_store_statistics)),
    );
}

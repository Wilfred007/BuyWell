use crate::config::Config;
use crate::handlers::address_handler;
use crate::middleware::auth::Authentication;
use actix_web::web;

pub fn configure_address_routes(cfg: &mut web::ServiceConfig, config: Config) {
    let auth = Authentication::user(config.clone());

    cfg.service(
        web::scope("/addresses")
            .wrap(auth) // Require authentication
            .route(
                "",
                web::post().to(address_handler::create_preferred_address),
            )
            .route("", web::get().to(address_handler::get_user_addresses))
            .route(
                "/default",
                web::get().to(address_handler::get_default_address),
            )
            .route(
                "/{address_id}",
                web::get().to(address_handler::get_address_by_id),
            )
            .route(
                "/{address_id}",
                web::put().to(address_handler::update_preferred_address),
            )
            .route(
                "/{address_id}",
                web::delete().to(address_handler::delete_preferred_address),
            )
            .route(
                "/{address_id}/set-default",
                web::patch().to(address_handler::set_default_address),
            ),
    );
}

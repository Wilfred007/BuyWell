use crate::config::Config;
use crate::handlers::contribution_handler;
use crate::middleware::Authentication;
use actix_web::web;

pub fn configure(cfg: &mut web::ServiceConfig, config: Config) {
    cfg.service(
        web::scope("/contributions")
            .route(
                "",
                web::post()
                    .to(contribution_handler::create_contribution)
                    .wrap(Authentication::user(config.clone())),
            )
            .route(
                "/{id}",
                web::get()
                    .to(contribution_handler::get_contribution)
                    .wrap(Authentication::user(config.clone())),
            )
            .route(
                "/{id}",
                web::patch()
                    .to(contribution_handler::update_contribution)
                    .wrap(Authentication::user(config.clone())),
            )
            .route(
                "/{id}/donate",
                web::post()
                    .to(contribution_handler::donate)
                    .wrap(Authentication::user(config.clone())),
            )
            .route(
                "/{id}/release",
                web::post()
                    .to(contribution_handler::release_funds)
                    .wrap(Authentication::user(config.clone())),
            )
            .route(
                "/{id}/leaderboard",
                web::get()
                    .to(contribution_handler::get_leaderboard)
                    .wrap(Authentication::user(config.clone())),
            )
            .route(
                "/{id}/recommendations",
                web::get()
                    .to(contribution_handler::get_recommendations)
                    .wrap(Authentication::user(config.clone())),
            )
            .route(
                "/{id}/cancel",
                web::post()
                    .to(contribution_handler::cancel_contribution)
                    .wrap(Authentication::user(config.clone())),
            ),
    );

    // Group-specific contributions list
    cfg.service(
        web::scope("/groups/{group_id}")
            .route(
                "/contributions",
                web::get()
                    .to(contribution_handler::get_group_contributions)
                    .wrap(Authentication::user(config.clone())),
            )
            .route(
                "/active-contribution",
                web::get()
                    .to(contribution_handler::get_active_group_contribution)
                    .wrap(Authentication::user(config.clone())),
            ),
    );
}

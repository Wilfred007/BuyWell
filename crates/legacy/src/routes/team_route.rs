use crate::config::Config;
use crate::handlers::team_handler;
use crate::middleware::Authentication;
use actix_web::web;

pub fn configure(cfg: &mut web::ServiceConfig) {
    let app_config = Config::from_env();

    cfg.service(
        web::scope("/team")
            .route(
                "/members",
                web::post()
                    .to(team_handler::add_team_member)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/members",
                web::get()
                    .to(team_handler::get_team_members)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/members",
                web::delete()
                    .to(team_handler::remove_team_member)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/permissions",
                web::put()
                    .to(team_handler::update_member_permissions)
                    .wrap(Authentication::user(app_config.clone())),
            ),
    );
}

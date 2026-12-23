use crate::config::Config;
use crate::handlers::invitation_handler;
use crate::middleware::Authentication;
use actix_web::web;

pub fn configure(cfg: &mut web::ServiceConfig) {
    let app_config = Config::from_env();

    cfg.service(
        web::scope("/invitations").route(
            "",
            web::post()
                .to(invitation_handler::create_invitation)
                .wrap(Authentication::user(app_config.clone())),
        ),
    );
}

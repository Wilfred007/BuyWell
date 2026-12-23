use crate::handlers::token_info::{refresh_token, token_info};
use actix_web::web::{self, ServiceConfig};

pub fn configure(cfg: &mut ServiceConfig) {
    cfg.service(
        web::scope("/token")
            .route("/info", web::get().to(token_info))
            .route("/refresh", web::post().to(refresh_token)),
    );
}

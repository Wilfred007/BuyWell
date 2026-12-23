use crate::handlers::ws_handler;
use actix_web::web;

pub fn configure_ws(cfg: &mut web::ServiceConfig) {
    cfg.route("/ws", web::get().to(ws_handler::ws_index)).route(
        "/call/{channel_id}",
        web::get().to(ws_handler::get_call_by_channel_id_handler),
    );
}

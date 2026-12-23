use crate::handlers::food_detection_handler::detect_food_handler;
use actix_web::web;

pub fn configure_food_detection_routes(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::scope("/food-detection").route("/detect", web::post().to(detect_food_handler)),
    );
}

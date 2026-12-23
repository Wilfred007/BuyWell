use crate::config::Config;
use crate::handlers::order_handler::update_order_status;
use crate::handlers::payment_handler::{paystack_webhook_handler, start_multi_store_checkout};
use crate::middleware::Authentication;
use actix_web::web;

pub fn configure(cfg: &mut web::ServiceConfig) {
    let config = Config::from_env();

    cfg.service(web::resource("/webhook/paystack").route(web::post().to(paystack_webhook_handler)));
    cfg.service(web::resource("/webhook/monnify").route(web::post().to(crate::handlers::payment_handler::monnify_webhook_handler)));

    // Multi-store checkout endpoint: mobile app sends cached cart here to get Paystack auth URL
    cfg.service(
        web::resource("/payments/multi-store/initialize")
            .route(web::post().to(start_multi_store_checkout))
            .wrap(Authentication::user(config.clone())),
    );

    cfg.service(
        web::resource("/payments/monnify/initialize")
            .route(web::post().to(crate::handlers::payment_handler::initiate_monnify_payment))
            .wrap(Authentication::user(config.clone())),
    );

    // Update order status endpoint (for store owners, requires authentication)
    cfg.service(
        web::resource("/orders/{order_id}/status").route(
            web::put()
                .to(update_order_status)
                .wrap(Authentication::user(config.clone())),
        ),
    );
}

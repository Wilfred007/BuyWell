use crate::config::Config;
use crate::handlers::{
    batch_candidates_handler, call_control_handler, call_handler,
    /* call_reviewing_handler, */ instant_product_handler, livekit_webhook_handler,
};
use crate::middleware::{Authentication, IdempotencyMiddleware};
use actix_web::web;

pub fn configure(cfg: &mut web::ServiceConfig) {
    // Get config for middleware
    let app_config = Config::from_env();

    // LiveKit webhook receiver: unauthenticated (signature-verified instead),
    // same pattern as /webhook/paystack and /webhook/monnify in payment_route.rs.
    // Shared infra for offline-contact-calling and vendor-PSTN-fallback.
    cfg.service(
        web::resource("/webhook/livekit")
            .route(web::post().to(livekit_webhook_handler::livekit_webhook_handler)),
    );

    cfg.service(
        web::scope("/calls")
            // Batch candidates endpoint (must be before /{call_id} routes)
            .route(
                "/batch-candidates",
                web::post()
                    .to(batch_candidates_handler::get_batch_candidates)
                    .wrap(Authentication::user(app_config.clone())),
            )
            // Batch state recovery endpoint
            .route(
                "/batches/{batch_id}",
                web::get()
                    .to(call_handler::get_batch_state)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "",
                web::post()
                    .to(call_handler::create_call)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/{call_id}/start",
                web::post()
                    .to(call_handler::start_call)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/{call_id}/end",
                web::post()
                    .to(call_handler::end_call)
                    .wrap(IdempotencyMiddleware::new())
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/{call_id}/accept",
                web::post()
                    .to(call_control_handler::accept_call)
                    .wrap(IdempotencyMiddleware::new())
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/{call_id}/decline",
                web::post()
                    .to(call_control_handler::decline_call)
                    .wrap(IdempotencyMiddleware::new())
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/{call_id}/reviewing",
                web::post()
                    .to(call_control_handler::mark_reviewing)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/{call_id}/status",
                web::get()
                    .to(call_control_handler::get_call_status)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/join",
                web::post()
                    .to(call_handler::join_call)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/{call_id}/leave",
                web::post()
                    .to(call_handler::leave_call)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/{call_id}/participants",
                web::get()
                    .to(call_handler::get_call_participants)
                    .wrap(Authentication::user(app_config.clone())),
            )
            // Instant product routes for calls
            .route(
                "/messages/instant-product",
                web::post()
                    .to(instant_product_handler::send_instant_product_call)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/messages/{message_id}/instant-product",
                web::get()
                    .to(instant_product_handler::get_instant_product)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/messages/{message_id}/respond",
                web::post()
                    .to(instant_product_handler::respond_to_instant_product)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/history",
                web::get()
                    .to(call_handler::get_call_history)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/{call_id}",
                web::get()
                    .to(call_handler::get_call_session)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/{call_id}/livekit-token",
                web::get()
                    .to(call_handler::get_livekit_token)
                    .wrap(Authentication::user(app_config.clone())),
            )
            .route(
                "/from-notification/{channel_id}",
                web::get()
                    .to(call_handler::get_call_from_notification)
                    .wrap(Authentication::user(app_config.clone())),
            ),
    );
}

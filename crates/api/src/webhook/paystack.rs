//! The Paystack collection webhook: `POST /v1/webhooks/paystack`.
//!
//! **This route is unauthenticated by design** and must be registered outside
//! every auth scope. Paystack has no bearer token; the request
//! is authenticated by an HMAC signature over the body, verified inside the use
//! case before the payload is parsed or recorded.
//!
//! It takes `web::Bytes` — the raw body — and never a deserialised one. A
//! parsed body re-serialised for verification has different bytes (key order,
//! whitespace, number formatting), the HMAC stops matching, and every genuine
//! delivery starts looking like a forgery.

use std::sync::Arc;

use actix_web::{web, HttpRequest};
use kudicall_app::wallet::handle_paystack_webhook::{HandlePaystackWebhook, WebhookOutcome};
use serde::Serialize;
use utoipa::ToSchema;

use crate::error::ApiError;
use crate::openapi::tags;

/// The header Paystack signs each delivery with.
const SIGNATURE_HEADER: &str = "x-paystack-signature";

/// What we did with a delivery.
#[derive(Debug, Serialize, ToSchema)]
pub struct WebhookAck {
    /// `credited`, `duplicate`, or `ignored`. Only ever sent to a caller whose
    /// signature already verified, so it discloses nothing to a stranger.
    #[schema(example = "credited")]
    pub status: &'static str,
}

impl From<WebhookOutcome> for WebhookAck {
    fn from(outcome: WebhookOutcome) -> Self {
        let status = match outcome {
            WebhookOutcome::Credited => "credited",
            WebhookOutcome::Duplicate => "duplicate",
            WebhookOutcome::Ignored => "ignored",
        };
        Self { status }
    }
}

/// Paystack collection callback.
///
/// Public by necessity — Paystack cannot hold a token. Authenticity comes from
/// the `x-paystack-signature` HMAC over the exact bytes of the body, checked
/// before anything else looks at the payload. Not for client use.
///
/// A redelivery answers 200 with `duplicate` and credits nothing: providers
/// redeliver by design, and a webhook endpoint that treats the second delivery
/// as new pays out twice.
#[utoipa::path(
    post,
    path = "/v1/webhooks/paystack",
    tag = tags::WEBHOOKS,
    request_body(
        content = String,
        description = "The raw Paystack event body. Signed, and read byte-for-byte as sent.",
        content_type = "application/json",
    ),
    params(
        ("x-paystack-signature" = String, Header, description = "HMAC-SHA512 of the raw body, keyed with our Paystack secret."),
    ),
    responses(
        (status = 200, description = "Delivery accepted: credited, already seen, or verified and not acted on", body = WebhookAck),
        (status = 401, description = "The signature did not verify. Nothing was recorded.", body = ApiError),
        (status = 500, description = "Verified, but unattributable — an unknown reference or a contradicted amount. Ours to investigate.", body = ApiError),
    ),
)]
pub async fn paystack_webhook_handler(
    req: HttpRequest,
    raw_body: web::Bytes,
    uc: web::Data<Arc<HandlePaystackWebhook>>,
) -> Result<web::Json<WebhookAck>, ApiError> {
    // A missing or non-ASCII signature is not distinguished from a wrong one:
    // all three are "this did not come from Paystack", and saying which would
    // help someone calibrate their next attempt.
    let signature = req
        .headers()
        .get(SIGNATURE_HEADER)
        .and_then(|value| value.to_str().ok())
        .ok_or_else(|| {
            tracing::warn!("paystack webhook without a usable signature header");
            ApiError::webhook_rejected()
        })?;

    let outcome = uc.execute(&raw_body, signature).await?;
    Ok(web::Json(outcome.into()))
}

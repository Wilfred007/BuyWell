//! Signature-verified LiveKit webhook endpoint.
use crate::{error::ApiError, openapi::tags};
use actix_web::{web, HttpRequest};
use kudicall_app::calls::handle_livekit_webhook::HandleLiveKitWebhook;
use serde::Serialize;
use std::sync::Arc;
use utoipa::ToSchema;

/// Acknowledges a verified LiveKit delivery.
#[derive(Debug, Serialize, ToSchema)]
pub struct LiveKitWebhookAck {
    /// Stable acknowledgement state.
    #[schema(example = "accepted")]
    pub status: &'static str,
}

/// Receive an authenticated LiveKit room/participant lifecycle event.
#[utoipa::path(
 post,path="/v1/webhooks/livekit",tag=tags::WEBHOOKS,
 request_body(content=String,content_type="application/json",description="Exact raw LiveKit webhook body bound to the authorization JWT."),
 params(("Authorization"=String,Header,description="LiveKit body-bound signed JWT.")),
 responses(
  (status=200,description="Verified delivery accepted",body=LiveKitWebhookAck),
  (status=401,description="Signature, body hash, or payload rejected",body=ApiError),
  (status=500,description="Verified lifecycle processing failed",body=ApiError)
 ))]
pub async fn livekit_webhook_handler(
    req: HttpRequest,
    body: web::Bytes,
    uc: web::Data<Arc<HandleLiveKitWebhook>>,
) -> Result<web::Json<LiveKitWebhookAck>, ApiError> {
    let authorization = req
        .headers()
        .get("Authorization")
        .and_then(|v| v.to_str().ok());
    uc.execute(&body, authorization).await?;
    Ok(web::Json(LiveKitWebhookAck { status: "accepted" }))
}

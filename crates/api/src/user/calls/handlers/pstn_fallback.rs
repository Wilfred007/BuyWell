//! Authenticated registered-callee PSTN fallback.
use crate::user::calls::dto::{CallResourcePath, PstnFallbackRequest, PstnFallbackResponse};
use crate::{
    authz::{Authorized, UseCalls},
    error::ApiError,
    extractor::ValidatedJson,
    openapi::tags,
};
use actix_web::{body::BoxBody, web, HttpRequest, HttpResponse, Responder};
use kudicall_app::calls::trigger_pstn_fallback::{TriggerPstnFallback, TriggerPstnFallbackCommand};
use std::sync::Arc;
use validator::Validate;

impl Responder for PstnFallbackResponse {
    type Body = BoxBody;
    fn respond_to(self, _: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Ok().json(self)
    }
}

/// Dial a ringing registered callee over PSTN.
///
/// Only the channel's caller may request fallback. The callee must have an active,
/// verified account and belong to the current ringing attempt. Routed batch calls
/// are unsupported. Duplicates within the configured window (five minutes by
/// default) return dispatched=false.
/// Shares daily PSTN limits of ten attempts per caller and three per target number.
#[utoipa::path(
    post, path = "/v1/calls/{id}/pstn-fallback", tag = tags::CALLS,
    params(("id" = String, Path, description = "Signaling channel identifier")),
    request_body = PstnFallbackRequest,
    responses(
        (status = 200, description = "Dial-out requested or duplicate skipped", body = PstnFallbackResponse),
        (status = 400, description = "Malformed request", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Actor cannot use calls or does not own the channel", body = ApiError),
        (status = 404, description = "Channel or active verified callee not found", body = ApiError),
        (status = 409, description = "Callee is not in the current ringing attempt", body = ApiError),
        (status = 422, description = "Request validation failed", body = ApiError),
        (status = 429, description = "Daily caller or target PSTN limit reached", body = ApiError),
        (status = 500, description = "Call lookup, reservation, or provider failed", body = ApiError),
        (status = 503, description = "No PSTN trunk has capacity", body = ApiError),
    ), security(("bearer_auth" = [])),
)]
pub async fn trigger_pstn_fallback_handler(
    actor: Authorized<UseCalls>,
    path: web::Path<CallResourcePath>,
    body: ValidatedJson<PstnFallbackRequest>,
    uc: web::Data<Arc<TriggerPstnFallback>>,
) -> Result<PstnFallbackResponse, ApiError> {
    let path = path.into_inner();
    path.validate()?;
    let receipt = uc
        .execute(TriggerPstnFallbackCommand {
            actor_id: actor.user_id(),
            channel_id: path.id,
            callee_user_id: body.into_inner().callee_user_id,
        })
        .await?;
    Ok(PstnFallbackResponse {
        dispatched: receipt.is_some(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[actix_web::test]
    async fn fallback_rejects_anonymous_requests_before_dependency_access() {
        let app = actix_web::test::init_service(actix_web::App::new().route(
            "/v1/calls/{id}/pstn-fallback",
            web::post().to(trigger_pstn_fallback_handler),
        ))
        .await;
        let request = actix_web::test::TestRequest::post()
            .uri("/v1/calls/channel-1/pstn-fallback")
            .set_json(serde_json::json!({"callee_user_id": kudicall_common::UserId::generate()}))
            .to_request();
        assert_eq!(
            actix_web::test::call_service(&app, request).await.status(),
            actix_web::http::StatusCode::UNAUTHORIZED
        );
    }
    #[test]
    fn fallback_payload_cannot_select_actor_or_phone() {
        for field in ["actor_id", "caller_id", "phone_number"] {
            let mut body =
                serde_json::json!({"callee_user_id": kudicall_common::UserId::generate()});
            body[field] = serde_json::json!("untrusted");
            assert!(serde_json::from_value::<PstnFallbackRequest>(body).is_err());
        }
    }
}

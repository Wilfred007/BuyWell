//! Validated HTTP contract for ephemeral, accepted-call calculator displays.

use std::sync::Arc;

use actix_web::web;
use kudicall_app::calls::share_calculator::{ShareCalculator, ShareCalculatorCommand};
use serde::Deserialize;
use utoipa::ToSchema;
use validator::{Validate, ValidationError};

use crate::authz::{Authorized, UseCalls};
use crate::error::ApiError;
use crate::extractor::ValidatedJson;
use crate::openapi::tags;
use crate::user::calls::dto::CallResourcePath;
use crate::user::calls::handlers::lifecycle::NoContentResponse;

/// A calculator display only; channel and sender identity come from URL and token.
#[derive(Debug, Deserialize, Validate, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ShareCalculatorRequest {
    /// Expression display text, never evaluated by the backend.
    #[schema(example = "12 + 3", min_length = 1, max_length = 512)]
    #[validate(length(min = 1, max = 512), custom(function = "nonblank"))]
    pub expression: String,
    /// Client's result display text, never interpreted as a payment or amount.
    #[schema(example = "15", min_length = 1, max_length = 128)]
    #[validate(length(min = 1, max = 128), custom(function = "nonblank"))]
    pub result: String,
}

fn nonblank(value: &str) -> Result<(), ValidationError> {
    if value.trim().is_empty() {
        Err(ValidationError::new("nonblank"))
    } else {
        Ok(())
    }
}

/// Share an ephemeral calculator display with accepted call participants.
///
/// The URL explicitly scopes the share to one call channel. Sender identity is
/// taken from the access token. No calculation, persistence, or payment occurs.
#[utoipa::path(
    post,
    path = "/v1/calls/{id}/calculator",
    tag = tags::CALLS,
    params(("id" = String, Path, description = "Call UUID or explicit signaling channel identifier")),
    request_body = ShareCalculatorRequest,
    responses(
        (status = 204, description = "Authorized display accepted for best-effort delivery, including sender echo"),
        (status = 400, description = "Malformed body, unexpected fields, or invalid request framing", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Calls permission missing or actor is not an actual accepted participant", body = ApiError),
        (status = 404, description = "The explicit call channel was not found", body = ApiError),
        (status = 409, description = "Call is ringing, terminal, or lacks authoritative accepted recipient legs", body = ApiError),
        (status = 422, description = "Identifier or bounded nonblank expression/result validation failed", body = ApiError),
        (status = 500, description = "Call authorization lookup failed", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn share_calculator_handler(
    actor: Authorized<UseCalls>,
    path: web::Path<CallResourcePath>,
    body: ValidatedJson<ShareCalculatorRequest>,
    uc: web::Data<Arc<ShareCalculator>>,
) -> Result<NoContentResponse, ApiError> {
    let path = path.into_inner();
    path.validate()?;
    let body = body.into_inner();
    uc.execute(ShareCalculatorCommand {
        call_id: path.id,
        sender_user_id: actor.user_id(),
        expression: body.expression,
        result: body.result,
    })
    .await?;
    Ok(NoContentResponse)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_channel_and_unknown_fields_cannot_be_injected() {
        for field in [
            "sender_name",
            "sender_user_id",
            "channel_id",
            "call_id",
            "amount",
        ] {
            let value =
                serde_json::json!({ "expression": "12 + 3", "result": "15", (field): "injected" });
            assert!(
                serde_json::from_value::<ShareCalculatorRequest>(value).is_err(),
                "{field}"
            );
        }
    }

    #[test]
    fn only_nonblank_bounded_display_strings_are_valid() {
        for value in [
            serde_json::json!({"expression":"", "result":"15"}),
            serde_json::json!({"expression":" \t\n", "result":"15"}),
            serde_json::json!({"expression":"12", "result":" \t"}),
            serde_json::json!({"expression":"x".repeat(513), "result":"15"}),
            serde_json::json!({"expression":"12", "result":"x".repeat(129)}),
        ] {
            let request: ShareCalculatorRequest = serde_json::from_value(value).unwrap();
            assert!(request.validate().is_err());
        }
        let request: ShareCalculatorRequest = serde_json::from_value(serde_json::json!({
            "expression": "é".repeat(512), "result": "x".repeat(128)
        }))
        .unwrap();
        assert!(request.validate().is_ok());
        for value in [
            serde_json::json!({"expression":12,"result":"15"}),
            serde_json::json!({"expression":"12","result":15}),
        ] {
            assert!(serde_json::from_value::<ShareCalculatorRequest>(value).is_err());
        }
    }
}

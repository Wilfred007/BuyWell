//! HTTP handlers for live call-participant presence.

use std::sync::Arc;

use actix_web::web;
use kudicall_app::calls::join_call::JoinCall;
use kudicall_app::calls::leave_call::LeaveCall;
use kudicall_app::calls::list_call_participants::ListCallParticipants;
use validator::Validate;

use super::lifecycle::NoContentResponse;
use crate::authz::{Authorized, UseCalls};
use crate::error::ApiError;
use crate::extractor::ValidatedJson;
use crate::openapi::tags;
use crate::user::calls::dto::{CallParticipantsResponse, CallResourcePath, JoinCallRequest};

/// Join a live call's media-presence roster.
#[utoipa::path(
    post,
    path = "/v1/calls/join",
    tag = tags::CALLS,
    request_body = JoinCallRequest,
    responses(
        (status = 200, description = "The participant connected and the current roster was returned", body = CallParticipantsResponse),
        (status = 400, description = "The request body could not be parsed", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The actor is not a participant in this call", body = ApiError),
        (status = 404, description = "No such call", body = ApiError),
        (status = 409, description = "The call is already terminal", body = ApiError),
        (status = 422, description = "The call identifier failed validation", body = ApiError),
        (status = 500, description = "Call presence persistence failed", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn join_call_handler(
    actor: Authorized<UseCalls>,
    body: ValidatedJson<JoinCallRequest>,
    uc: web::Data<Arc<JoinCall>>,
) -> Result<CallParticipantsResponse, ApiError> {
    let command = body.into_inner().into_command(actor.user_id());
    Ok(uc.execute(command).await?.into())
}

/// Leave a call's live media-presence roster.
#[utoipa::path(
    post,
    path = "/v1/calls/{id}/leave",
    tag = tags::CALLS,
    params(("id" = String, Path, description = "Call UUID or signaling channel identifier")),
    responses(
        (status = 204, description = "The participant disconnected"),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The actor is not a participant in this call", body = ApiError),
        (status = 404, description = "The call or connected presence was not found", body = ApiError),
        (status = 422, description = "The call identifier failed validation", body = ApiError),
        (status = 500, description = "Presence persistence or call termination failed", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn leave_call_handler(
    actor: Authorized<UseCalls>,
    path: web::Path<CallResourcePath>,
    uc: web::Data<Arc<LeaveCall>>,
) -> Result<NoContentResponse, ApiError> {
    let path = path.into_inner();
    path.validate()?;
    let participant = uc.execute(path.into_leave_command(actor.user_id())).await?;
    drop(participant);
    Ok(NoContentResponse)
}

/// List the connected participants in a call.
#[utoipa::path(
    get,
    path = "/v1/calls/{id}/participants",
    tag = tags::CALLS,
    params(("id" = String, Path, description = "Call UUID or signaling channel identifier")),
    responses(
        (status = 200, description = "Current connected participant roster", body = CallParticipantsResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The actor is not a participant in this call", body = ApiError),
        (status = 404, description = "No such call", body = ApiError),
        (status = 422, description = "The call identifier failed validation", body = ApiError),
        (status = 500, description = "Call presence lookup failed", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_call_participants_handler(
    actor: Authorized<UseCalls>,
    path: web::Path<CallResourcePath>,
    uc: web::Data<Arc<ListCallParticipants>>,
) -> Result<CallParticipantsResponse, ApiError> {
    let path = path.into_inner();
    path.validate()?;
    Ok(uc
        .execute(path.into_participants_query(actor.user_id()))
        .await?
        .into())
}

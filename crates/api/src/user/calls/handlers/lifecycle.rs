//! Call lifecycle handlers: initiation, control, history, and session reads.
//!
//! These handlers only extract authenticated input, convert API DTOs into
//! application commands, execute one use case, and convert the result back.

use std::sync::Arc;

use actix_web::body::BoxBody;
use actix_web::{web, HttpRequest, HttpResponse, Responder};
use kudicall_app::calls::accept_call::AcceptCall;
use kudicall_app::calls::decline_call::DeclineCall;
use kudicall_app::calls::end_call::EndCall;
use kudicall_app::calls::get_call_history::GetCallHistory;
use kudicall_app::calls::get_call_session::GetCallSession;
use kudicall_app::calls::initiate_call_workflow::InitiateCallWorkflow;
use kudicall_app::calls::mark_reviewing::MarkReviewing;
use kudicall_app::calls::update_questionnaire::UpdateQuestionnaire;
use utoipa::ToSchema;
use validator::Validate;

use crate::authz::{Authorized, UseCalls};
use crate::error::ApiError;
use crate::extractor::ValidatedJson;
use crate::openapi::tags;
use crate::user::calls::dto::{
    AcceptCallResponse, CallHistoryQuery, CallHistoryResponse, CallResourcePath,
    CallSessionResponse, DeclineCallRequest, EndCallResponse, InitiateCallRequest,
    InitiateCallResponse, UpdateQuestionnaireRequest,
};

/// An empty successful response with no representation body.
#[derive(Debug, Clone, Copy, ToSchema)]
pub struct NoContentResponse;

impl Responder for NoContentResponse {
    type Body = BoxBody;

    fn respond_to(self, _request: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::NoContent().finish()
    }
}

impl From<()> for NoContentResponse {
    fn from((): ()) -> Self {
        Self
    }
}

/// Start a direct, store, category, or keyword call.
///
/// The authenticated user is always the caller. Store and bulk targets require
/// a confirmed questionnaire; bulk targets additionally require ranking input.
#[utoipa::path(
    post,
    path = "/v1/calls",
    tag = tags::CALLS,
    request_body = InitiateCallRequest,
    responses(
        (status = 201, description = "The call was initiated or queued", body = InitiateCallResponse),
        (status = 400, description = "The request body could not be parsed", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller may not use calls", body = ApiError),
        (status = 404, description = "The target store or its call settings were not found", body = ApiError),
        (status = 422, description = "Validation failed or the call target cannot be reached", body = ApiError),
        (status = 500, description = "Call persistence or orchestration failed", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn initiate_call_handler(
    actor: Authorized<UseCalls>,
    body: ValidatedJson<InitiateCallRequest>,
    uc: web::Data<Arc<InitiateCallWorkflow>>,
) -> Result<InitiateCallResponse, ApiError> {
    let command = body.into_inner().into_command(actor.user_id())?;
    Ok(uc.execute(command).await?.into())
}

/// Accept a ringing call.
///
/// Only the active callee may accept. A successful response includes fresh,
/// short-lived room credentials for the authenticated callee.
#[utoipa::path(
    post,
    path = "/v1/calls/{id}/accept",
    tag = tags::CALLS,
    params(("id" = String, Path, description = "Call UUID or signaling channel identifier")),
    responses(
        (status = 200, description = "The call was accepted and room credentials were issued", body = AcceptCallResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller may not use calls or is not this call's callee", body = ApiError),
        (status = 404, description = "No such call", body = ApiError),
        (status = 409, description = "The call is terminal, another callee won, or the dispatch window expired", body = ApiError),
        (status = 422, description = "The call identifier failed validation", body = ApiError),
        (status = 500, description = "Call persistence, signaling, or room-token issuance failed", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn accept_call_handler(
    actor: Authorized<UseCalls>,
    path: web::Path<CallResourcePath>,
    uc: web::Data<Arc<AcceptCall>>,
) -> Result<AcceptCallResponse, ApiError> {
    let path = path.into_inner();
    path.validate()?;
    let command = path.into_accept_command(actor.user_id());
    Ok(uc.execute(command).await?.into())
}

/// Decline a ringing call.
///
/// Only the active callee may decline. Optional bounded free text is retained
/// with the call without inventing a server-side decline taxonomy.
#[utoipa::path(
    post,
    path = "/v1/calls/{id}/decline",
    tag = tags::CALLS,
    params(("id" = String, Path, description = "Call UUID or signaling channel identifier")),
    request_body = DeclineCallRequest,
    responses(
        (status = 204, description = "The call was declined"),
        (status = 400, description = "The request body could not be parsed", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller may not use calls or is not this call's callee", body = ApiError),
        (status = 404, description = "No such call", body = ApiError),
        (status = 409, description = "The call is terminal, another callee won, or the dispatch window expired", body = ApiError),
        (status = 422, description = "Decline details failed validation", body = ApiError),
        (status = 500, description = "Call persistence or dispatch signaling failed", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn decline_call_handler(
    actor: Authorized<UseCalls>,
    path: web::Path<CallResourcePath>,
    body: ValidatedJson<DeclineCallRequest>,
    uc: web::Data<Arc<DeclineCall>>,
) -> Result<NoContentResponse, ApiError> {
    let path = path.into_inner();
    path.validate()?;
    let command = body.into_inner().into_command(path.id, actor.user_id());
    Ok(uc.execute(command).await?.into())
}

/// End a ringing or accepted call.
///
/// The authenticated actor must be the caller or a callee on the channel.
#[utoipa::path(
    post,
    path = "/v1/calls/{id}/end",
    tag = tags::CALLS,
    params(("id" = String, Path, description = "Call UUID or signaling channel identifier")),
    responses(
        (status = 200, description = "The call reached its terminal state", body = EndCallResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller may not use calls or is not a call participant", body = ApiError),
        (status = 404, description = "No such call", body = ApiError),
        (status = 409, description = "The call was already terminal", body = ApiError),
        (status = 422, description = "The call identifier failed validation", body = ApiError),
        (status = 500, description = "Call persistence or dispatch signaling failed", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn end_call_handler(
    actor: Authorized<UseCalls>,
    path: web::Path<CallResourcePath>,
    uc: web::Data<Arc<EndCall>>,
) -> Result<EndCallResponse, ApiError> {
    let path = path.into_inner();
    path.validate()?;
    let command = path.into_end_command(actor.user_id());
    Ok(uc.execute(command).await?.into())
}

/// Mark an active bulk call as being reviewed.
///
/// This acknowledgement is meaningful only for the candidate whose current
/// dispatch window is active; stale acknowledgements are safe no-ops.
#[utoipa::path(
    post,
    path = "/v1/calls/{id}/reviewing",
    tag = tags::CALLS,
    params(("id" = String, Path, description = "Call UUID or signaling channel identifier")),
    responses(
        (status = 204, description = "The reviewing acknowledgement was handled"),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller may not use calls", body = ApiError),
        (status = 404, description = "No such call", body = ApiError),
        (status = 422, description = "The call identifier failed validation", body = ApiError),
        (status = 500, description = "Call lookup or dispatch signaling failed", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn mark_reviewing_handler(
    actor: Authorized<UseCalls>,
    path: web::Path<CallResourcePath>,
    uc: web::Data<Arc<MarkReviewing>>,
) -> Result<NoContentResponse, ApiError> {
    let path = path.into_inner();
    path.validate()?;
    let command = path.into_reviewing_command(actor.user_id());
    Ok(uc.execute(command).await?.into())
}

/// Replace a ringing or accepted store or bulk call's confirmed questionnaire.
///
/// The request is a complete replacement and only the authenticated caller
/// who owns the channel may apply it.
#[utoipa::path(
    put,
    path = "/v1/calls/{id}/questionnaire",
    tag = tags::CALLS,
    params(("id" = String, Path, description = "Signaling channel identifier")),
    request_body = UpdateQuestionnaireRequest,
    responses(
        (status = 204, description = "The questionnaire was replaced"),
        (status = 400, description = "The request body could not be parsed", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller may not use calls or does not own the call", body = ApiError),
        (status = 404, description = "No such call", body = ApiError),
        (status = 409, description = "The call is already terminal", body = ApiError),
        (status = 422, description = "The questionnaire failed validation or this dispatch does not support replacement", body = ApiError),
        (status = 500, description = "Questionnaire persistence failed", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn update_questionnaire_handler(
    actor: Authorized<UseCalls>,
    path: web::Path<CallResourcePath>,
    body: ValidatedJson<UpdateQuestionnaireRequest>,
    uc: web::Data<Arc<UpdateQuestionnaire>>,
) -> Result<NoContentResponse, ApiError> {
    let path = path.into_inner();
    path.validate()?;
    let command = body.into_inner().into_command(path.id, actor.user_id());
    Ok(uc.execute(command).await?.into())
}

/// List the authenticated user's recent calls.
///
/// Results are newest first and bounded by the validated limit. A caller can
/// never select another user's history.
#[utoipa::path(
    get,
    path = "/v1/calls/history",
    tag = tags::CALLS,
    params(CallHistoryQuery),
    responses(
        (status = 200, description = "The authenticated user's call history", body = CallHistoryResponse),
        (status = 400, description = "The pagination query could not be parsed", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller may not use calls", body = ApiError),
        (status = 422, description = "The history limit failed validation", body = ApiError),
        (status = 500, description = "Call history lookup failed", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_call_history_handler(
    actor: Authorized<UseCalls>,
    query: web::Query<CallHistoryQuery>,
    uc: web::Data<Arc<GetCallHistory>>,
) -> Result<CallHistoryResponse, ApiError> {
    let query = query.into_inner();
    query.validate()?;
    let query = query.into_query(actor.user_id());
    Ok(uc.execute(query).await?.into())
}

/// Get one call's current session state.
///
/// The authenticated actor must be a participant. An accepted callee also
/// receives fresh short-lived room credentials; other participants do not.
#[utoipa::path(
    get,
    path = "/v1/calls/{id}",
    tag = tags::CALLS,
    params(("id" = String, Path, description = "Call UUID or signaling channel identifier")),
    responses(
        (status = 200, description = "The call state visible to this participant", body = CallSessionResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller may not use calls or is not a call participant", body = ApiError),
        (status = 404, description = "No such call", body = ApiError),
        (status = 422, description = "The call identifier failed validation", body = ApiError),
        (status = 500, description = "Call lookup or room-token issuance failed", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_call_session_handler(
    actor: Authorized<UseCalls>,
    path: web::Path<CallResourcePath>,
    uc: web::Data<Arc<GetCallSession>>,
) -> Result<CallSessionResponse, ApiError> {
    let path = path.into_inner();
    path.validate()?;
    let query = path.into_session_query(actor.user_id());
    Ok(uc.execute(query).await?.into())
}

#[cfg(test)]
mod tests {
    use std::future::Future;

    use actix_web::http::StatusCode;
    use actix_web::test as actix_test;
    use chrono::{TimeZone, Utc};
    use kudicall_app::calls::accept_call::AcceptCallReceipt;
    use kudicall_app::calls::end_call::EndCallReceipt;
    use kudicall_app::calls::get_call_session::CallSessionView;
    use kudicall_app::calls::initiate_call::InitiateCallOutcome;
    use kudicall_app::calls::initiate_call_workflow::InitiateCallWorkflowOutcome;
    use kudicall_app::error::UseCaseError;
    use kudicall_common::{CallId, UserId};
    use kudicall_domain::calls::{Call, CallStatus, CallType, DispatchKind};

    use super::*;
    use crate::user::calls::dto::{
        CallIntentTypeDto, CallTargetKindDto, CallTargetRequest, CallTypeDto, FrequencyTypeDto,
        LocationTypeDto, QuestionnaireRequest, UpdateQuestionnaireRequest, UrgencyLevelDto,
    };

    async fn execute_fake<C, O, R, F, Fut>(command: C, execute: F) -> Result<R, ApiError>
    where
        R: From<O>,
        F: FnOnce(C) -> Fut,
        Fut: Future<Output = Result<O, UseCaseError>>,
    {
        Ok(execute(command).await?.into())
    }

    fn timestamp() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0)
            .single()
            .expect("fixed timestamp is valid")
    }

    fn call(caller_id: UserId, callee_user_id: UserId) -> Call {
        Call::new(
            CallId::generate(),
            caller_id,
            DispatchKind::Direct { callee_user_id },
            CallType::Audio,
            "channel-1".to_string(),
            timestamp(),
        )
    }

    fn response_status(response: impl Responder) -> StatusCode {
        let request = actix_test::TestRequest::default().to_http_request();
        response.respond_to(&request).status()
    }

    fn questionnaire() -> QuestionnaireRequest {
        QuestionnaireRequest {
            intent_type: CallIntentTypeDto::ReadyToBuy,
            request_description: "I need a verified electrician to inspect repeated power trips and replace damaged breakers in my home today.".to_string(),
            urgency_level: UrgencyLevelDto::VeryUrgent,
            is_one_time: true,
            location_type: Some(LocationTypeDto::Home),
            frequency_type: FrequencyTypeDto::Once,
            images: Vec::new(),
        }
    }

    #[actix_web::test]
    async fn initiate_call_handler_executes_the_workflow_and_returns_created() {
        let caller_id = UserId::generate();
        let callee_id = UserId::generate();
        let command = InitiateCallRequest {
            target: CallTargetRequest {
                kind: CallTargetKindDto::Direct,
                callee_user_id: Some(callee_id.to_string()),
                store_id: None,
                category_id: None,
                keyword_id: None,
            },
            call_type: CallTypeDto::Audio,
            questionnaire: None,
            ranking: None,
        }
        .into_command(caller_id)
        .expect("valid direct-call request");

        let response: InitiateCallResponse = execute_fake(command, move |command| async move {
            assert_eq!(command.caller_id, caller_id);
            Ok(InitiateCallWorkflowOutcome::Initiated {
                outcome: InitiateCallOutcome {
                    calls: vec![call(caller_id, callee_id)],
                    channel_id: "channel-1".to_string(),
                },
            })
        })
        .await
        .expect("fake workflow succeeds");

        assert_eq!(response_status(response), StatusCode::CREATED);
    }

    #[actix_web::test]
    async fn accept_call_handler_executes_for_the_authenticated_actor() {
        let actor_id = UserId::generate();
        let command = CallResourcePath {
            id: "channel-1".to_string(),
        }
        .into_accept_command(actor_id);

        let response: AcceptCallResponse = execute_fake(command, move |command| async move {
            assert_eq!(command.accepting_user_id, actor_id);
            Ok(AcceptCallReceipt {
                channel_id: command.id,
                livekit_token: "short-lived-token".to_string(),
                server_url: "wss://calls.example.test".to_string(),
            })
        })
        .await
        .expect("fake accept succeeds");

        assert_eq!(response_status(response), StatusCode::OK);
    }

    #[actix_web::test]
    async fn decline_call_handler_executes_for_the_authenticated_actor() {
        let actor_id = UserId::generate();
        let command = DeclineCallRequest {
            reason: Some("unavailable".to_string()),
            other_reason: None,
        }
        .into_command("channel-1".to_string(), actor_id);

        let response: NoContentResponse = execute_fake(command, move |command| async move {
            assert_eq!(command.declining_user_id, actor_id);
            Ok(())
        })
        .await
        .expect("fake decline succeeds");

        assert_eq!(response_status(response), StatusCode::NO_CONTENT);
    }

    #[actix_web::test]
    async fn end_call_handler_executes_for_the_authenticated_actor() {
        let actor_id = UserId::generate();
        let command = CallResourcePath {
            id: "channel-1".to_string(),
        }
        .into_end_command(actor_id);

        let response: EndCallResponse = execute_fake(command, move |command| async move {
            assert_eq!(command.ended_by, actor_id);
            Ok(EndCallReceipt {
                status: CallStatus::Missed,
                ended_at: timestamp(),
                duration_seconds: None,
            })
        })
        .await
        .expect("fake end succeeds");

        assert_eq!(response_status(response), StatusCode::OK);
    }

    #[actix_web::test]
    async fn mark_reviewing_handler_executes_for_the_authenticated_actor() {
        let actor_id = UserId::generate();
        let command = CallResourcePath {
            id: "channel-1".to_string(),
        }
        .into_reviewing_command(actor_id);

        let response: NoContentResponse = execute_fake(command, move |command| async move {
            assert_eq!(command.reviewing_user_id, actor_id);
            Ok(())
        })
        .await
        .expect("fake reviewing acknowledgement succeeds");

        assert_eq!(response_status(response), StatusCode::NO_CONTENT);
    }

    #[actix_web::test]
    async fn update_questionnaire_handler_executes_for_the_authenticated_actor() {
        let actor_id = UserId::generate();
        let command = UpdateQuestionnaireRequest {
            questionnaire: questionnaire(),
        }
        .into_command("channel-1".to_string(), actor_id);

        let response: NoContentResponse = execute_fake(command, move |command| async move {
            assert_eq!(command.caller_id, actor_id);
            Ok(())
        })
        .await
        .expect("fake questionnaire update succeeds");

        assert_eq!(response_status(response), StatusCode::NO_CONTENT);
    }

    #[actix_web::test]
    async fn get_call_history_handler_executes_for_the_authenticated_actor() {
        let actor_id = UserId::generate();
        let command = CallHistoryQuery { limit: 20 }.into_query(actor_id);

        let response: CallHistoryResponse = execute_fake(command, move |command| async move {
            assert_eq!(command.user_id, actor_id);
            Ok(vec![call(actor_id, UserId::generate())])
        })
        .await
        .expect("fake history lookup succeeds");

        assert_eq!(response_status(response), StatusCode::OK);
    }

    #[actix_web::test]
    async fn get_call_session_handler_executes_for_the_authenticated_actor() {
        let actor_id = UserId::generate();
        let command = CallResourcePath {
            id: "channel-1".to_string(),
        }
        .into_session_query(actor_id);

        let response: CallSessionResponse = execute_fake(command, move |command| async move {
            assert_eq!(command.requesting_user_id, actor_id);
            Ok(CallSessionView {
                call: call(actor_id, UserId::generate()),
                livekit_token: None,
                server_url: None,
            })
        })
        .await
        .expect("fake session lookup succeeds");

        assert_eq!(response_status(response), StatusCode::OK);
    }

    #[test]
    fn no_content_response_uses_204_without_a_body() {
        assert_eq!(response_status(NoContentResponse), StatusCode::NO_CONTENT);
    }
}

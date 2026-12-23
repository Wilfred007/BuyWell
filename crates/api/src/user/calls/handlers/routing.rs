//! Routed-batch handlers for previews, activation, and candidate actions.

use std::sync::Arc;

use actix_web::web;
use kudicall_app::error::UseCaseError;
use kudicall_app::routing::accept_dispatch_attempt::{
    AcceptDispatchAttempt, AcceptDispatchAttemptOutcome,
};
use kudicall_app::routing::decline_dispatch_attempt::{
    DeclineDispatchAttempt, DeclineDispatchAttemptOutcome,
};
use kudicall_app::routing::get_batch_state::GetBatchState;
use kudicall_app::routing::mark_dispatch_attempt_reviewing::{
    MarkDispatchAttemptReviewing, MarkDispatchAttemptReviewingOutcome,
};
use kudicall_app::routing::preview_batch_candidates::PreviewBatchCandidates;
use kudicall_app::routing::start_batch_dispatch::{StartBatchDispatch, StartBatchDispatchOutcome};
use kudicall_domain::calls::RoutingSessionStatus;
use kudicall_domain::DomainError;
use validator::Validate;

use crate::authz::{Authorized, UseCalls};
use crate::error::ApiError;
use crate::extractor::ValidatedJson;
use crate::openapi::tags;
use crate::user::calls::dto::{
    BatchResourcePath, BatchStateResponse, DeclineDispatchAttemptRequest,
    DispatchAttemptResourcePath, PreviewBatchCandidatesRequest, PreviewBatchCandidatesResponse,
    RoutingSessionResponse, StartBatchDispatchRequest,
};

/// Preview and persist a stable routed-batch candidate snapshot.
///
/// The authenticated user owns any created preview. An empty candidate pool is
/// returned as a successful, explicit `no_candidates` result without a batch.
#[utoipa::path(
    post,
    path = "/v1/calls/batches",
    tag = tags::CALLS,
    request_body = PreviewBatchCandidatesRequest,
    responses(
        (status = 200, description = "A stable preview was created, or no callable candidates were found", body = PreviewBatchCandidatesResponse),
        (status = 400, description = "The request body could not be parsed", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller may not use calls", body = ApiError),
        (status = 422, description = "The routing target or call type failed validation", body = ApiError),
        (status = 500, description = "Candidate ranking or preview persistence failed", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn preview_batch_candidates_handler(
    actor: Authorized<UseCalls>,
    body: ValidatedJson<PreviewBatchCandidatesRequest>,
    uc: web::Data<Arc<PreviewBatchCandidates>>,
) -> Result<PreviewBatchCandidatesResponse, ApiError> {
    let command = body.into_inner().into_command(actor.user_id())?;
    Ok(uc.execute(command).await?.into())
}

/// Read one customer-owned routed batch's authoritative state.
///
/// Missing batches and batches owned by another customer are deliberately
/// indistinguishable, preventing ownership probing.
#[utoipa::path(
    get,
    path = "/v1/calls/batches/{batch_id}",
    tag = tags::CALLS,
    params(("batch_id" = String, Path, description = "Batch UUID returned by preview")),
    responses(
        (status = 200, description = "The customer-owned batch's current state", body = BatchStateResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller may not use calls", body = ApiError),
        (status = 404, description = "No such customer-owned routing batch", body = ApiError),
        (status = 422, description = "The batch id is not a valid UUID", body = ApiError),
        (status = 500, description = "The batch state could not be read", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_batch_state_handler(
    actor: Authorized<UseCalls>,
    path: web::Path<BatchResourcePath>,
    uc: web::Data<Arc<GetBatchState>>,
) -> Result<BatchStateResponse, ApiError> {
    let path = path.into_inner();
    path.validate()?;
    let query = path.into_query(actor.user_id())?;
    Ok(uc.execute(query).await?.into())
}

/// Activate a customer-owned preview and begin sequential dispatch.
///
/// Activation attaches the required questionnaire and client-generated
/// ephemeral signaling channel, then atomically rings the first candidate.
#[utoipa::path(
    post,
    path = "/v1/calls/batches/{batch_id}/start",
    tag = tags::CALLS,
    params(("batch_id" = String, Path, description = "Batch UUID returned by preview")),
    request_body = StartBatchDispatchRequest,
    responses(
        (status = 200, description = "Dispatch started, was already active, or had no candidates to ring", body = RoutingSessionResponse),
        (status = 400, description = "The request body could not be parsed", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller may not use calls", body = ApiError),
        (status = 404, description = "No such customer-owned routing batch", body = ApiError),
        (status = 409, description = "The preview expired or the batch is already terminal", body = ApiError),
        (status = 422, description = "The batch id, channel id, or questionnaire failed validation", body = ApiError),
        (status = 500, description = "Batch activation persistence failed", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn start_batch_dispatch_handler(
    actor: Authorized<UseCalls>,
    path: web::Path<BatchResourcePath>,
    body: ValidatedJson<StartBatchDispatchRequest>,
    uc: web::Data<Arc<StartBatchDispatch>>,
) -> Result<RoutingSessionResponse, ApiError> {
    let path = path.into_inner();
    path.validate()?;
    let batch_id = path.parse_batch_id()?;
    let command = body.into_inner().into_command(batch_id, actor.user_id());
    map_start_outcome(uc.execute(command).await?)
}

/// Accept the currently active routed dispatch attempt.
///
/// The authenticated actor must belong to the attempt's persisted store. A
/// retry by the same winner returns the connected session idempotently.
#[utoipa::path(
    post,
    path = "/v1/calls/dispatch-attempts/{attempt_id}/accept",
    tag = tags::CALLS,
    params(("attempt_id" = String, Path, description = "Routed dispatch attempt UUID")),
    responses(
        (status = 200, description = "The attempt was accepted, or the same winner's result was replayed", body = RoutingSessionResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller may not use calls or does not belong to the attempt's store", body = ApiError),
        (status = 404, description = "No such routed dispatch attempt", body = ApiError),
        (status = 409, description = "The attempt is stale, the session is resolved, or another actor won", body = ApiError),
        (status = 422, description = "The attempt id is not a valid UUID", body = ApiError),
        (status = 500, description = "Attempt acceptance persistence failed", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn accept_dispatch_attempt_handler(
    actor: Authorized<UseCalls>,
    path: web::Path<DispatchAttemptResourcePath>,
    uc: web::Data<Arc<AcceptDispatchAttempt>>,
) -> Result<RoutingSessionResponse, ApiError> {
    let path = path.into_inner();
    path.validate()?;
    let command = path.into_accept_command(actor.user_id())?;
    map_accept_outcome(uc.execute(command).await?)
}

/// Decline the currently active routed dispatch attempt.
///
/// Optional bounded free text is retained without imposing a server-side
/// reason taxonomy. A successful decline advances or exhausts the batch.
#[utoipa::path(
    post,
    path = "/v1/calls/dispatch-attempts/{attempt_id}/decline",
    tag = tags::CALLS,
    params(("attempt_id" = String, Path, description = "Routed dispatch attempt UUID")),
    request_body = DeclineDispatchAttemptRequest,
    responses(
        (status = 200, description = "The batch advanced to its next candidate or exhausted its candidate pool", body = RoutingSessionResponse),
        (status = 400, description = "The request body could not be parsed", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller may not use calls or does not belong to the attempt's store", body = ApiError),
        (status = 404, description = "No such routed dispatch attempt", body = ApiError),
        (status = 409, description = "The attempt is stale or its session is already resolved", body = ApiError),
        (status = 422, description = "The attempt id or decline reason failed validation", body = ApiError),
        (status = 500, description = "The decline and batch advancement could not be persisted", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn decline_dispatch_attempt_handler(
    actor: Authorized<UseCalls>,
    path: web::Path<DispatchAttemptResourcePath>,
    body: ValidatedJson<DeclineDispatchAttemptRequest>,
    uc: web::Data<Arc<DeclineDispatchAttempt>>,
) -> Result<RoutingSessionResponse, ApiError> {
    let path = path.into_inner();
    path.validate()?;
    let attempt_id = path.parse_attempt_id()?;
    let command = body.into_inner().into_command(attempt_id, actor.user_id());
    map_decline_outcome(uc.execute(command).await?)
}

/// Mark the currently active routed attempt as being reviewed.
///
/// The acknowledgement preserves the original ring deadline. Repeating it
/// returns the same session without publishing duplicate progress.
#[utoipa::path(
    post,
    path = "/v1/calls/dispatch-attempts/{attempt_id}/reviewing",
    tag = tags::CALLS,
    params(("attempt_id" = String, Path, description = "Routed dispatch attempt UUID")),
    responses(
        (status = 200, description = "The attempt is marked reviewing, including an idempotent replay", body = RoutingSessionResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller may not use calls or does not belong to the attempt's store", body = ApiError),
        (status = 404, description = "No such routed dispatch attempt", body = ApiError),
        (status = 409, description = "The attempt is stale or its session is already resolved", body = ApiError),
        (status = 422, description = "The attempt id is not a valid UUID", body = ApiError),
        (status = 500, description = "The reviewing acknowledgement could not be persisted", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn mark_dispatch_attempt_reviewing_handler(
    actor: Authorized<UseCalls>,
    path: web::Path<DispatchAttemptResourcePath>,
    uc: web::Data<Arc<MarkDispatchAttemptReviewing>>,
) -> Result<RoutingSessionResponse, ApiError> {
    let path = path.into_inner();
    path.validate()?;
    let command = path.into_reviewing_command(actor.user_id())?;
    map_reviewing_outcome(uc.execute(command).await?)
}

fn map_start_outcome(
    outcome: StartBatchDispatchOutcome,
) -> Result<RoutingSessionResponse, ApiError> {
    match outcome {
        StartBatchDispatchOutcome::Started { session, .. }
        | StartBatchDispatchOutcome::AlreadyActive { session }
        | StartBatchDispatchOutcome::NoCandidates { session } => Ok((*session).into()),
        StartBatchDispatchOutcome::Expired => Err(routing_conflict(
            RoutingSessionStatus::Previewed,
            RoutingSessionStatus::Ringing,
        )),
        StartBatchDispatchOutcome::AlreadyTerminal { status } => {
            Err(routing_conflict(status, RoutingSessionStatus::Ringing))
        }
    }
}

fn map_accept_outcome(
    outcome: AcceptDispatchAttemptOutcome,
) -> Result<RoutingSessionResponse, ApiError> {
    match outcome {
        AcceptDispatchAttemptOutcome::Accepted { session, .. }
        | AcceptDispatchAttemptOutcome::AlreadyAcceptedBySelf { session, .. } => {
            Ok((*session).into())
        }
        AcceptDispatchAttemptOutcome::AcceptedByOther { accepted_by } => {
            Err(UseCaseError::AcceptRaceLost { accepted_by }.into())
        }
        AcceptDispatchAttemptOutcome::Stale { .. } => {
            Err(UseCaseError::StaleDispatchAttempt.into())
        }
        AcceptDispatchAttemptOutcome::SessionResolved { status } => {
            Err(routing_conflict(status, RoutingSessionStatus::Connected))
        }
        AcceptDispatchAttemptOutcome::NotAuthorized => Err(store_forbidden()),
        AcceptDispatchAttemptOutcome::NotFound => Err(attempt_not_found()),
    }
}

fn map_decline_outcome(
    outcome: DeclineDispatchAttemptOutcome,
) -> Result<RoutingSessionResponse, ApiError> {
    match outcome {
        DeclineDispatchAttemptOutcome::Advanced { session, .. }
        | DeclineDispatchAttemptOutcome::Exhausted { session } => Ok((*session).into()),
        DeclineDispatchAttemptOutcome::Stale { .. } => {
            Err(UseCaseError::StaleDispatchAttempt.into())
        }
        DeclineDispatchAttemptOutcome::SessionResolved { status } => {
            Err(routing_conflict(status, RoutingSessionStatus::Ringing))
        }
        DeclineDispatchAttemptOutcome::NotAuthorized => Err(store_forbidden()),
        DeclineDispatchAttemptOutcome::NotFound => Err(attempt_not_found()),
    }
}

fn map_reviewing_outcome(
    outcome: MarkDispatchAttemptReviewingOutcome,
) -> Result<RoutingSessionResponse, ApiError> {
    match outcome {
        MarkDispatchAttemptReviewingOutcome::Marked { session, .. }
        | MarkDispatchAttemptReviewingOutcome::AlreadyReviewing { session, .. } => {
            Ok((*session).into())
        }
        MarkDispatchAttemptReviewingOutcome::Stale { .. } => {
            Err(UseCaseError::StaleDispatchAttempt.into())
        }
        MarkDispatchAttemptReviewingOutcome::SessionResolved { status } => {
            Err(routing_conflict(status, RoutingSessionStatus::Reviewing))
        }
        MarkDispatchAttemptReviewingOutcome::NotAuthorized => Err(store_forbidden()),
        MarkDispatchAttemptReviewingOutcome::NotFound => Err(attempt_not_found()),
    }
}

fn routing_conflict(from: RoutingSessionStatus, to: RoutingSessionStatus) -> ApiError {
    UseCaseError::from(DomainError::InvalidRoutingSessionTransition { from, to }).into()
}

fn store_forbidden() -> ApiError {
    UseCaseError::from(DomainError::NotAuthorizedForStore).into()
}

fn attempt_not_found() -> ApiError {
    UseCaseError::from(DomainError::VendorQueueAttemptNotFound).into()
}

#[cfg(test)]
mod tests {
    use std::future::Future;

    use actix_web::http::StatusCode;
    use actix_web::ResponseError;
    use kudicall_app::routing::accept_dispatch_attempt::AcceptDispatchAttemptCommand;
    use kudicall_app::routing::decline_dispatch_attempt::DeclineDispatchAttemptCommand;
    use kudicall_app::routing::get_batch_state::{BatchState, GetBatchStateQuery};
    use kudicall_app::routing::mark_dispatch_attempt_reviewing::MarkDispatchAttemptReviewingCommand;
    use kudicall_app::routing::preview_batch_candidates::{
        PreviewBatchCandidatesCommand, PreviewBatchCandidatesOutcome,
    };
    use kudicall_app::routing::start_batch_dispatch::StartBatchDispatchCommand;
    use kudicall_common::{RoutingSessionId, UserId, VendorQueueAttemptId};
    use kudicall_domain::calls::{BulkTarget, CallType, RoutingSession, VendorQueueStatus};

    use super::*;
    use crate::user::calls::dto::{
        BulkTargetKindDto, BulkTargetRequest, CallIntentTypeDto, CallTypeDto, FrequencyTypeDto,
        LocationTypeDto, QuestionnaireRequest, UrgencyLevelDto,
    };

    async fn execute_fake<C, O, R, F, Fut, M>(command: C, execute: F, map: M) -> Result<R, ApiError>
    where
        F: FnOnce(C) -> Fut,
        Fut: Future<Output = Result<O, UseCaseError>>,
        M: FnOnce(O) -> Result<R, ApiError>,
    {
        map(execute(command).await?)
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

    fn session(customer_id: UserId) -> RoutingSession {
        let now =
            chrono::DateTime::from_timestamp(1_700_000_000, 0).expect("fixed timestamp is valid");
        RoutingSession::preview(
            RoutingSessionId::generate(),
            customer_id,
            uuid::Uuid::new_v4(),
            BulkTarget::Category(41),
            CallType::Audio,
            Vec::new(),
            now + chrono::Duration::minutes(5),
            now,
        )
    }

    #[actix_web::test]
    async fn preview_handler_scopes_the_persisted_preview_to_the_actor() {
        let customer_id = UserId::generate();
        let command = PreviewBatchCandidatesRequest {
            target: BulkTargetRequest {
                kind: BulkTargetKindDto::Category,
                category_id: Some(41),
                keyword_id: None,
            },
            call_type: CallTypeDto::Audio,
        }
        .into_command(customer_id)
        .expect("valid preview request");

        let response: PreviewBatchCandidatesResponse = execute_fake(
            command,
            move |command: PreviewBatchCandidatesCommand| async move {
                assert_eq!(command.customer_id, customer_id);
                Ok(PreviewBatchCandidatesOutcome::Created {
                    session: Box::new(session(customer_id)),
                })
            },
            |outcome| Ok(outcome.into()),
        )
        .await
        .expect("fake preview succeeds");

        assert!(matches!(
            response,
            PreviewBatchCandidatesResponse::Created { .. }
        ));
    }

    #[actix_web::test]
    async fn batch_state_handler_scopes_lookup_to_the_actor() {
        let customer_id = UserId::generate();
        let batch_id = uuid::Uuid::new_v4();
        let query = BatchResourcePath {
            batch_id: batch_id.to_string(),
        }
        .into_query(customer_id)
        .expect("valid batch id");

        let response: BatchStateResponse = execute_fake(
            query,
            move |query: GetBatchStateQuery| async move {
                assert_eq!(query.customer_id, customer_id);
                assert_eq!(query.batch_id, batch_id);
                Ok(BatchState {
                    session: session(customer_id),
                    active_attempt_id: None,
                })
            },
            |outcome| Ok(outcome.into()),
        )
        .await
        .expect("fake batch lookup succeeds");

        assert_eq!(response.active_attempt_id, None);
    }

    #[actix_web::test]
    async fn start_handler_uses_the_actor_and_client_channel() {
        let customer_id = UserId::generate();
        let batch_id = uuid::Uuid::new_v4();
        let request = StartBatchDispatchRequest {
            channel_id: "ephemeral-channel-1".to_string(),
            questionnaire: questionnaire(),
        };
        assert!(request.validate().is_ok());
        let command = request.into_command(batch_id, customer_id);

        let response: RoutingSessionResponse = execute_fake(
            command,
            move |command: StartBatchDispatchCommand| async move {
                assert_eq!(command.customer_id, customer_id);
                assert_eq!(command.batch_id, batch_id);
                assert_eq!(command.channel_id, "ephemeral-channel-1");
                Ok(StartBatchDispatchOutcome::AlreadyActive {
                    session: Box::new(session(customer_id)),
                })
            },
            map_start_outcome,
        )
        .await
        .expect("fake batch start succeeds");

        assert!(matches!(
            response.status,
            crate::user::calls::dto::RoutingSessionStatusDto::Previewed
        ));
    }

    #[test]
    fn start_handler_rejects_empty_and_oversized_channel_ids() {
        for channel_id in [String::new(), "x".repeat(256)] {
            let request = StartBatchDispatchRequest {
                channel_id,
                questionnaire: questionnaire(),
            };
            assert!(request.validate().is_err());
        }
    }

    #[test]
    fn start_handler_maps_expired_and_terminal_batches_to_conflict() {
        for outcome in [
            StartBatchDispatchOutcome::Expired,
            StartBatchDispatchOutcome::AlreadyTerminal {
                status: RoutingSessionStatus::Connected,
            },
        ] {
            let error = map_start_outcome(outcome).expect_err("start must conflict");
            assert_eq!(error.status_code(), StatusCode::CONFLICT);
        }
    }

    #[actix_web::test]
    async fn accept_handler_uses_the_actor_and_reports_a_lost_race() {
        let actor_id = UserId::generate();
        let winner_id = UserId::generate();
        let attempt_id = VendorQueueAttemptId::generate();
        let command = DispatchAttemptResourcePath {
            attempt_id: attempt_id.to_string(),
        }
        .into_accept_command(actor_id)
        .expect("valid attempt id");

        let error = execute_fake(
            command,
            move |command: AcceptDispatchAttemptCommand| async move {
                assert_eq!(command.accepting_user_id, actor_id);
                Ok(AcceptDispatchAttemptOutcome::AcceptedByOther {
                    accepted_by: winner_id,
                })
            },
            map_accept_outcome,
        )
        .await
        .expect_err("the losing actor receives a conflict");

        assert_eq!(error.status_code(), StatusCode::CONFLICT);
    }

    #[actix_web::test]
    async fn decline_handler_uses_the_actor_and_maps_stale_attempts() {
        let actor_id = UserId::generate();
        let attempt_id = VendorQueueAttemptId::generate();
        let request = DeclineDispatchAttemptRequest {
            reason: Some("outside coverage".to_string()),
        };
        let command = request.into_command(attempt_id, actor_id);

        let error = execute_fake(
            command,
            move |command: DeclineDispatchAttemptCommand| async move {
                assert_eq!(command.declining_user_id, actor_id);
                assert_eq!(command.reason.as_deref(), Some("outside coverage"));
                Ok(DeclineDispatchAttemptOutcome::Stale {
                    status: VendorQueueStatus::Timeout,
                })
            },
            map_decline_outcome,
        )
        .await
        .expect_err("a stale decline receives a conflict");

        assert_eq!(error.status_code(), StatusCode::CONFLICT);
    }

    #[test]
    fn decline_handler_rejects_an_oversized_free_text_reason() {
        let request = DeclineDispatchAttemptRequest {
            reason: Some("x".repeat(501)),
        };
        assert!(request.validate().is_err());
    }

    #[actix_web::test]
    async fn reviewing_handler_uses_the_actor_and_maps_stale_attempts() {
        let actor_id = UserId::generate();
        let attempt_id = VendorQueueAttemptId::generate();
        let command = DispatchAttemptResourcePath {
            attempt_id: attempt_id.to_string(),
        }
        .into_reviewing_command(actor_id)
        .expect("valid attempt id");

        let error = execute_fake(
            command,
            move |command: MarkDispatchAttemptReviewingCommand| async move {
                assert_eq!(command.reviewing_user_id, actor_id);
                Ok(MarkDispatchAttemptReviewingOutcome::Stale {
                    status: VendorQueueStatus::Rejected,
                })
            },
            map_reviewing_outcome,
        )
        .await
        .expect_err("a stale reviewing mark receives a conflict");

        assert_eq!(error.status_code(), StatusCode::CONFLICT);
    }
}

//! Call-waiting queue handlers for `/v1/calls/queue/{queue_id}`.

use std::sync::Arc;

use actix_web::web;
use kudicall_app::calls::cancel_queued_call::CancelQueuedCall;
use kudicall_app::calls::get_queue_position::GetQueuePosition;

use crate::authz::{Authorized, UseCalls};
use crate::error::ApiError;
use crate::openapi::tags;
use crate::user::calls::dto::{QueueEntryResponse, QueuePositionResponse, QueueResourcePath};

/// Cancel one of the caller's queued calls.
///
/// The queue entry must still be waiting and must belong to the authenticated
/// caller. A successful cancellation also closes the remaining position gap.
#[utoipa::path(
    delete,
    path = "/v1/calls/queue/{queue_id}",
    tag = tags::CALLS,
    params(
        ("queue_id" = String, Path, description = "Queue entry UUID"),
    ),
    responses(
        (status = 200, description = "The cancelled queue entry", body = QueueEntryResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller may not use calls or does not own this queue entry", body = ApiError),
        (status = 404, description = "No such queue entry", body = ApiError),
        (status = 409, description = "The queue entry is no longer waiting", body = ApiError),
        (status = 422, description = "The queue entry id is not a valid UUID", body = ApiError),
        (status = 500, description = "The queue state could not be persisted", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn cancel_queued_call_handler(
    actor: Authorized<UseCalls>,
    path: web::Path<QueueResourcePath>,
    uc: web::Data<Arc<CancelQueuedCall>>,
) -> Result<QueueEntryResponse, ApiError> {
    let command = path.into_inner().into_cancel_command(actor.user_id())?;
    Ok(uc.execute(command).await?.into())
}

/// Read whether a call is still queued and its current position.
///
/// A missing, expired, or otherwise resolved queue entry is represented by a
/// successful response with `queued: false` rather than a not-found error.
#[utoipa::path(
    get,
    path = "/v1/calls/queue/{queue_id}",
    tag = tags::CALLS,
    params(
        ("queue_id" = String, Path, description = "Queue entry UUID"),
    ),
    responses(
        (status = 200, description = "The queue entry's current active position, or queued false when absent or resolved", body = QueuePositionResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller may not use calls", body = ApiError),
        (status = 422, description = "The queue entry id is not a valid UUID", body = ApiError),
        (status = 500, description = "The queue position could not be read", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_queue_position_handler(
    _actor: Authorized<UseCalls>,
    path: web::Path<QueueResourcePath>,
    uc: web::Data<Arc<GetQueuePosition>>,
) -> Result<QueuePositionResponse, ApiError> {
    let query = path.into_inner().into_position_query()?;
    Ok(uc.execute(query).await?.into())
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;
    use std::sync::{Arc, Mutex};

    use actix_web::{test, web, FromRequest};
    use chrono::{DateTime, Duration, TimeZone, Utc};
    use kudicall_app::calls::cancel_queued_call::CancelQueuedCall;
    use kudicall_app::calls::get_queue_position::GetQueuePosition;
    use kudicall_common::{Clock, StoreId, UserId};
    use kudicall_domain::calls::port::{
        AddToQueueOutcome, AddToQueueRequest, BeginQueueConnectionOutcome, CallQueueRepository,
        CancelQueuedCallOutcome, MarkQueueConnectedOutcome, QueuePosition,
    };
    use kudicall_domain::calls::{
        CallIntentType, CallQueueEntry, CallQueueRequest, CallQueueStatus, FrequencyType,
        UrgencyLevel,
    };
    use kudicall_domain::error::DomainError;
    use kudicall_domain::identity::{AccessTokenVerifier, UserRole, VerifiedAccess};
    use uuid::Uuid;

    use super::{cancel_queued_call_handler, get_queue_position_handler};
    use crate::authz::{Authorized, UseCalls};
    use crate::user::calls::dto::{CallQueueStatusDto, QueueResourcePath};

    struct FakeVerifier {
        user_id: UserId,
    }

    struct FixedClock(DateTime<Utc>);

    impl Clock for FixedClock {
        fn now(&self) -> DateTime<Utc> {
            self.0
        }
    }

    impl AccessTokenVerifier for FakeVerifier {
        fn verify(&self, token: &str) -> Result<VerifiedAccess, DomainError> {
            if token != "valid" {
                return Err(DomainError::InvalidAccessToken);
            }
            Ok(VerifiedAccess {
                user_id: self.user_id,
                role: UserRole::Buyer,
            })
        }
    }

    struct FakeQueueRepository {
        entry: Mutex<CallQueueEntry>,
        position: Mutex<Option<QueuePosition>>,
        cancelling_caller: Mutex<Option<UserId>>,
    }

    #[async_trait::async_trait]
    impl CallQueueRepository for FakeQueueRepository {
        async fn are_all_recipients_busy(
            &self,
            _recipient_user_ids: &[UserId],
        ) -> Result<bool, DomainError> {
            Ok(false)
        }

        async fn add_to_queue(
            &self,
            _request: &AddToQueueRequest,
        ) -> Result<AddToQueueOutcome, DomainError> {
            Ok(AddToQueueOutcome::Full)
        }

        async fn get_next_queued_call(
            &self,
            _store_id: StoreId,
            _now: DateTime<Utc>,
        ) -> Result<Option<CallQueueEntry>, DomainError> {
            Ok(None)
        }

        async fn connect_queued_call(
            &self,
            _queue_id: Uuid,
            _callee_id: UserId,
            _channel_id: &str,
            _now: DateTime<Utc>,
        ) -> Result<BeginQueueConnectionOutcome, DomainError> {
            Ok(BeginQueueConnectionOutcome::NotFound)
        }

        async fn mark_queued_call_connected(
            &self,
            _queue_id: Uuid,
            _now: DateTime<Utc>,
        ) -> Result<MarkQueueConnectedOutcome, DomainError> {
            Ok(MarkQueueConnectedOutcome::NotFound)
        }

        async fn cancel_queued_call(
            &self,
            queue_id: Uuid,
            caller_id: UserId,
            now: DateTime<Utc>,
        ) -> Result<CancelQueuedCallOutcome, DomainError> {
            *self.cancelling_caller.lock().unwrap() = Some(caller_id);
            let mut entry = self.entry.lock().unwrap();
            if entry.id != queue_id {
                return Ok(CancelQueuedCallOutcome::NotFound);
            }
            if entry.caller_id != caller_id {
                return Ok(CancelQueuedCallOutcome::NotAuthorized);
            }
            entry.status = CallQueueStatus::Cancelled;
            entry.updated_at = now;
            Ok(CancelQueuedCallOutcome::Cancelled {
                entry: entry.clone(),
            })
        }

        async fn get_queue_position(
            &self,
            _queue_id: Uuid,
        ) -> Result<Option<QueuePosition>, DomainError> {
            Ok(*self.position.lock().unwrap())
        }

        async fn cleanup_expired_entries(&self, _now: DateTime<Utc>) -> Result<u64, DomainError> {
            Ok(0)
        }
    }

    fn now() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0)
            .single()
            .expect("fixed timestamp is valid")
    }

    fn queue_entry(caller_id: UserId) -> CallQueueEntry {
        CallQueueEntry::new(
            Uuid::new_v4(),
            StoreId::generate(),
            caller_id,
            CallQueueRequest {
                intent_type: CallIntentType::ReadyToBuy,
                request_description: "I need this product delivered today".to_string(),
                urgency_level: UrgencyLevel::VeryUrgent,
                is_one_time: true,
                location_type: None,
                frequency_type: FrequencyType::Once,
            },
            NonZeroU32::new(2).expect("test position is non-zero"),
            now() + Duration::minutes(2),
            now(),
        )
    }

    fn repository(caller_id: UserId, position: Option<QueuePosition>) -> Arc<FakeQueueRepository> {
        Arc::new(FakeQueueRepository {
            entry: Mutex::new(queue_entry(caller_id)),
            position: Mutex::new(position),
            cancelling_caller: Mutex::new(None),
        })
    }

    async fn actor(user_id: UserId) -> Authorized<UseCalls> {
        let verifier: Arc<dyn AccessTokenVerifier> = Arc::new(FakeVerifier { user_id });
        let request = test::TestRequest::default()
            .insert_header(("Authorization", "Bearer valid"))
            .app_data(web::Data::new(verifier))
            .to_http_request();
        Authorized::<UseCalls>::extract(&request)
            .await
            .expect("valid test access token is authorized for calls")
    }

    #[actix_web::test]
    async fn cancel_returns_the_caller_owned_entry_in_its_terminal_state() {
        let caller_id = UserId::generate();
        let queue = repository(caller_id, None);
        let queue_id = queue.entry.lock().unwrap().id;
        let clock: Arc<dyn Clock> = Arc::new(FixedClock(now()));
        let use_case = web::Data::new(Arc::new(CancelQueuedCall::new(queue.clone(), clock)));

        let response = cancel_queued_call_handler(
            actor(caller_id).await,
            web::Path::from(QueueResourcePath {
                queue_id: queue_id.to_string(),
            }),
            use_case,
        )
        .await
        .expect("caller-owned queued call can be cancelled");

        assert_eq!(response.queue_id, queue_id.to_string());
        assert!(matches!(response.status, CallQueueStatusDto::Cancelled));
        assert_eq!(*queue.cancelling_caller.lock().unwrap(), Some(caller_id));
    }

    #[actix_web::test]
    async fn get_position_returns_the_active_one_based_position_and_length() {
        let caller_id = UserId::generate();
        let queue = repository(
            caller_id,
            Some(QueuePosition {
                position: NonZeroU32::new(2).expect("test position is non-zero"),
                total_in_queue: NonZeroU32::new(4).expect("test length is non-zero"),
            }),
        );
        let queue_id = queue.entry.lock().unwrap().id;
        let use_case = web::Data::new(Arc::new(GetQueuePosition::new(queue)));

        let response = get_queue_position_handler(
            actor(caller_id).await,
            web::Path::from(QueueResourcePath {
                queue_id: queue_id.to_string(),
            }),
            use_case,
        )
        .await
        .expect("active queue entry has a position");

        assert!(response.queued);
        assert_eq!(response.position, Some(2));
        assert_eq!(response.total_in_queue, Some(4));
    }

    #[actix_web::test]
    async fn get_position_returns_queued_false_when_the_entry_is_absent_or_resolved() {
        let caller_id = UserId::generate();
        let queue = repository(caller_id, None);
        let queue_id = queue.entry.lock().unwrap().id;
        let use_case = web::Data::new(Arc::new(GetQueuePosition::new(queue)));

        let response = get_queue_position_handler(
            actor(caller_id).await,
            web::Path::from(QueueResourcePath {
                queue_id: queue_id.to_string(),
            }),
            use_case,
        )
        .await
        .expect("an absent queue state is a successful lookup");

        assert!(!response.queued);
        assert_eq!(response.position, None);
        assert_eq!(response.total_in_queue, None);
    }
}

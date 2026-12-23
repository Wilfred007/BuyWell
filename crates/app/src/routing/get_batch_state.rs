//! [`GetBatchState`]: the authoritative, customer-scoped poll view of one
//! routing session's current state, used to recover after a missed push
//! or a reconnect. Mirrors `crates/legacy/src/services/call/call_handler.rs:648-732`
//! (customer-scoped session lookup at :660-672, ordered candidates at
//! :674-684, active attempt derivation at :705-709, response fields at
//! :711-725).

use std::sync::Arc;

use kudicall_common::{UserId, VendorQueueAttemptId};
use kudicall_domain::calls::port::RoutingSessionRepository;
use kudicall_domain::calls::{RoutingSession, VendorQueueStatus};
use kudicall_domain::error::DomainError;
use uuid::Uuid;

use crate::error::UseCaseError;

/// A request for one routing session's current, authoritative state.
pub struct GetBatchStateQuery {
    /// The client-facing batch id.
    pub batch_id: Uuid,
    /// Who is asking. Scoped in the lookup itself, not checked afterward.
    pub customer_id: UserId,
}

/// One routing session's full recoverable state.
#[derive(Debug)]
pub struct BatchState {
    /// The session, with every attempt in persisted position order.
    pub session: RoutingSession,
    /// The sole attempt currently `Ringing`/`Reviewing`, if any.
    pub active_attempt_id: Option<VendorQueueAttemptId>,
}

/// Reads one routing session's current, customer-scoped state.
pub struct GetBatchState {
    sessions: Arc<dyn RoutingSessionRepository>,
}

impl GetBatchState {
    /// Build the use case.
    pub fn new(sessions: Arc<dyn RoutingSessionRepository>) -> Self {
        Self { sessions }
    }

    /// Return an owned snapshot of `query.batch_id`.
    ///
    /// # Transaction boundary
    ///
    /// A single read; no transaction and no external side effect.
    ///
    /// # Errors
    ///
    /// [`DomainError::RoutingSessionNotFound`] for both a missing batch and
    /// one owned by a different customer — the two are indistinguishable
    /// by design, so ownership cannot be probed. [`DomainError::Storage`]
    /// if hydration finds more than one `Ringing`/`Reviewing` attempt,
    /// which the aggregate invariant forbids; that is an adapter bug, not
    /// a client error.
    pub async fn execute(&self, query: GetBatchStateQuery) -> Result<BatchState, UseCaseError> {
        let session = self
            .sessions
            .find_by_batch_for_customer(query.batch_id, query.customer_id)
            .await?
            .ok_or(DomainError::RoutingSessionNotFound)?;

        let mut active = session.attempts.iter().filter(|a| {
            matches!(
                a.status,
                VendorQueueStatus::Ringing | VendorQueueStatus::Reviewing
            )
        });
        let active_attempt_id = active.next().map(|a| a.id);
        if active.next().is_some() {
            return Err(DomainError::Storage(
                "more than one attempt is Ringing/Reviewing on the same routing session"
                    .to_string(),
            )
            .into());
        }

        Ok(BatchState {
            session,
            active_attempt_id,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::{TimeZone, Utc};
    use kudicall_common::{
        Clock, KeywordId, RoutingSessionId, StoreId, TestClock, UserId, VendorQueueAttemptId,
    };
    use kudicall_domain::calls::value_object::{BulkTarget, TerminalReason};
    use kudicall_domain::calls::{CallType, RoutingSession, VendorQueueAttempt};
    use kudicall_domain::error::DomainError;

    use super::{GetBatchState, GetBatchStateQuery};
    use crate::error::UseCaseError;
    use crate::routing::testing::dependencies;

    fn clock() -> Arc<TestClock> {
        Arc::new(TestClock::new(
            Utc.timestamp_opt(1_700_000_000, 0).single().unwrap(),
        ))
    }

    fn attempt(position: u32) -> VendorQueueAttempt {
        VendorQueueAttempt::new(
            VendorQueueAttemptId::generate(),
            StoreId::generate(),
            position,
            None,
            None,
            None,
            None,
            None,
        )
    }

    fn preview(customer_id: UserId, attempts: Vec<VendorQueueAttempt>) -> RoutingSession {
        RoutingSession::preview(
            RoutingSessionId::generate(),
            customer_id,
            uuid::Uuid::new_v4(),
            BulkTarget::Keyword(KeywordId::generate()),
            CallType::Audio,
            attempts,
            clock().now() + chrono::Duration::minutes(5),
            clock().now(),
        )
    }

    #[tokio::test]
    async fn returns_candidates_in_persisted_position_order() {
        let customer_id = UserId::generate();
        let session = preview(customer_id, vec![attempt(0), attempt(1), attempt(2)]);
        let batch_id = session.batch_id;
        let (deps, _state) = dependencies(clock());
        deps.sessions.create_preview(&session).await.unwrap();
        let use_case = GetBatchState::new(deps.sessions);

        let result = use_case
            .execute(GetBatchStateQuery {
                batch_id,
                customer_id,
            })
            .await
            .unwrap();

        assert_eq!(
            result
                .session
                .attempts
                .iter()
                .map(|a| a.position)
                .collect::<Vec<_>>(),
            [0, 1, 2]
        );
    }

    #[tokio::test]
    async fn derives_the_ringing_or_reviewing_attempt_as_active() {
        let customer_id = UserId::generate();
        let session = preview(customer_id, vec![attempt(0)]);
        let batch_id = session.batch_id;
        let (deps, _state) = dependencies(clock());
        deps.sessions.create_preview(&session).await.unwrap();
        deps.sessions
            .start_dispatch(
                batch_id,
                customer_id,
                "channel-1",
                &questionnaire(),
                clock().now(),
                clock().now() + chrono::Duration::seconds(25),
            )
            .await
            .unwrap();
        let use_case = GetBatchState::new(deps.sessions);

        let result = use_case
            .execute(GetBatchStateQuery {
                batch_id,
                customer_id,
            })
            .await
            .unwrap();

        assert_eq!(
            result.active_attempt_id,
            Some(result.session.attempts[0].id)
        );
    }

    #[tokio::test]
    async fn a_preview_has_no_active_attempt() {
        let customer_id = UserId::generate();
        let session = preview(customer_id, vec![attempt(0)]);
        let batch_id = session.batch_id;
        let (deps, _state) = dependencies(clock());
        deps.sessions.create_preview(&session).await.unwrap();
        let use_case = GetBatchState::new(deps.sessions);

        let result = use_case
            .execute(GetBatchStateQuery {
                batch_id,
                customer_id,
            })
            .await
            .unwrap();

        assert_eq!(result.active_attempt_id, None);
    }

    #[tokio::test]
    async fn wrong_owner_is_indistinguishable_from_missing() {
        let session = preview(UserId::generate(), vec![attempt(0)]);
        let batch_id = session.batch_id;
        let (deps, _state) = dependencies(clock());
        deps.sessions.create_preview(&session).await.unwrap();
        let use_case = GetBatchState::new(deps.sessions);

        let wrong_owner_error = use_case
            .execute(GetBatchStateQuery {
                batch_id,
                customer_id: UserId::generate(),
            })
            .await
            .unwrap_err();
        let missing_error = use_case
            .execute(GetBatchStateQuery {
                batch_id: uuid::Uuid::new_v4(),
                customer_id: UserId::generate(),
            })
            .await
            .unwrap_err();

        assert!(matches!(
            wrong_owner_error,
            UseCaseError::Domain(DomainError::RoutingSessionNotFound)
        ));
        assert!(matches!(
            missing_error,
            UseCaseError::Domain(DomainError::RoutingSessionNotFound)
        ));
    }

    #[tokio::test]
    async fn two_active_attempts_are_rejected_as_corrupt_state() {
        // Both attempts Ringing at once should be impossible through any
        // real repository write path (this fake's own advance/exhaust logic
        // never produces it) -- constructed directly here to prove the use
        // case still refuses to trust a corrupt read rather than silently
        // picking one.
        use kudicall_domain::calls::VendorQueueStatus;
        let customer_id = UserId::generate();
        let mut session = preview(customer_id, vec![attempt(0), attempt(1)]);
        session.attempts[0].status = VendorQueueStatus::Ringing;
        session.attempts[1].status = VendorQueueStatus::Ringing;
        let batch_id = session.batch_id;
        let (deps, _state) = dependencies(clock());
        deps.sessions.create_preview(&session).await.unwrap();
        let use_case = GetBatchState::new(deps.sessions);

        let error = use_case
            .execute(GetBatchStateQuery {
                batch_id,
                customer_id,
            })
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            UseCaseError::Domain(DomainError::Storage(_))
        ));
    }

    #[tokio::test]
    async fn terminal_reason_accepted_attempt_and_revisions_are_preserved() {
        let customer_id = UserId::generate();
        let owner_id = UserId::generate();
        let session = preview(customer_id, vec![attempt(0)]);
        let batch_id = session.batch_id;
        let store_id = session.attempts[0].store_id;
        let (deps, state) = dependencies(clock());
        state
            .stores
            .lock()
            .unwrap()
            .push(kudicall_domain::commerce::Store::new(
                store_id,
                owner_id,
                "S".to_string(),
                None,
                kudicall_domain::commerce::StoreType::Service,
                seven_day_hours(),
                clock().now(),
            ));
        deps.sessions.create_preview(&session).await.unwrap();
        let started = deps
            .sessions
            .start_dispatch(
                batch_id,
                customer_id,
                "channel-1",
                &questionnaire(),
                clock().now(),
                clock().now() + chrono::Duration::seconds(25),
            )
            .await
            .unwrap();
        let kudicall_domain::calls::port::StartDispatchWriteOutcome::Started { attempt, .. } =
            started
        else {
            panic!("expected Started");
        };
        deps.sessions
            .try_accept_attempt(attempt.id, owner_id, clock().now())
            .await
            .unwrap();
        let use_case = GetBatchState::new(deps.sessions);

        let result = use_case
            .execute(GetBatchStateQuery {
                batch_id,
                customer_id,
            })
            .await
            .unwrap();

        assert_eq!(
            result.session.terminal_reason,
            Some(TerminalReason::Accepted)
        );
        assert_eq!(result.session.accepted_attempt_id, Some(attempt.id));
        assert!(result.session.revision > 1);
        assert_eq!(result.active_attempt_id, None);
    }

    fn questionnaire() -> kudicall_domain::calls::Questionnaire {
        kudicall_domain::calls::Questionnaire {
            intent_type: kudicall_domain::calls::value_object::CallIntentType::ReadyToBuy,
            request_description: "a fixed test request".to_string(),
            urgency_level: kudicall_domain::calls::value_object::UrgencyLevel::VeryUrgent,
            is_one_time: true,
            location_type: None,
            frequency_type: kudicall_domain::calls::value_object::FrequencyType::Once,
            images: Vec::new(),
        }
    }

    fn seven_day_hours() -> kudicall_domain::commerce::StoreHours {
        let days = [
            chrono::Weekday::Mon,
            chrono::Weekday::Tue,
            chrono::Weekday::Wed,
            chrono::Weekday::Thu,
            chrono::Weekday::Fri,
            chrono::Weekday::Sat,
            chrono::Weekday::Sun,
        ]
        .into_iter()
        .map(|day_of_week| kudicall_domain::commerce::DayHours {
            day_of_week,
            open_time: None,
            close_time: None,
        })
        .collect();
        kudicall_domain::commerce::StoreHours::new(days).unwrap()
    }
}

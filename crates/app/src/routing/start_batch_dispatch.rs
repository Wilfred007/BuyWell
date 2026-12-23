//! [`StartBatchDispatch`]: activate a valid customer-owned preview,
//! atomically ring the first attempt, and emit post-commit start/ring
//! effects. A parity addition — the spec's six-name use-case list omitted
//! the operation that moves a batch from `Previewed` to `Ringing`, without
//! which the other six are unreachable after preview. Mirrors
//! `crates/legacy/src/services/call/start_call_handler.rs:758-923` and
//! `routing_session_service.rs:127-183`, then
//! `sequential_routing_service.rs:110-327` for first-vendor ringing.

use std::sync::Arc;

use kudicall_common::{Clock, UserId};
use kudicall_domain::calls::port::{
    RoutingEvent, RoutingEventPublisher, RoutingSessionRepository, StartDispatchWriteOutcome,
};
use kudicall_domain::calls::{
    Questionnaire, RoutingSession, RoutingSessionStatus, VendorQueueAttempt,
};
use kudicall_domain::commerce::{StoreRepository, StoreTeamMemberRepository};
use uuid::Uuid;

use crate::error::UseCaseError;
use crate::routing::dispatch_next::DispatchNext;

/// The response window given to the first candidate. Mirrors legacy's
/// 25-second per-vendor ring timeout (owner-confirmed unchanged).
const RING_TIMEOUT_SECONDS: i64 = 25;

/// A request to activate a previewed batch and begin ringing it.
pub struct StartBatchDispatchCommand {
    /// The client-facing batch id.
    pub batch_id: Uuid,
    /// Who owns the preview. Scoped in the repository lookup itself.
    pub customer_id: UserId,
    /// The signaling channel to attach.
    pub channel_id: String,
    /// The confirmed pre-call questionnaire.
    pub questionnaire: Questionnaire,
}

/// What activation produced.
#[derive(Debug)]
pub enum StartBatchDispatchOutcome {
    /// Activation and the first ring both committed.
    Started {
        /// The now-active session.
        session: Box<RoutingSession>,
        /// The now-ringing first attempt.
        active_attempt: Box<VendorQueueAttempt>,
    },
    /// Dispatch was already started by an earlier call; recovered, not
    /// re-rung.
    AlreadyActive {
        /// The already-active session.
        session: Box<RoutingSession>,
    },
    /// The preview's deadline has passed.
    Expired,
    /// The batch already reached a terminal state.
    AlreadyTerminal {
        /// The terminal status found.
        status: RoutingSessionStatus,
    },
    /// The preview has no attempts to ring.
    NoCandidates {
        /// The still-previewed session.
        session: Box<RoutingSession>,
    },
}

/// Activates a previewed batch and rings its first candidate.
pub struct StartBatchDispatch {
    sessions: Arc<dyn RoutingSessionRepository>,
    dispatch_next: DispatchNext,
    events: Arc<dyn RoutingEventPublisher>,
    clock: Arc<dyn Clock>,
}

impl StartBatchDispatch {
    /// Build the use case.
    pub fn new(
        sessions: Arc<dyn RoutingSessionRepository>,
        stores: Arc<dyn StoreRepository>,
        team_members: Arc<dyn StoreTeamMemberRepository>,
        events: Arc<dyn RoutingEventPublisher>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            sessions,
            dispatch_next: DispatchNext::new(stores, team_members, events.clone()),
            events,
            clock,
        }
    }

    /// Activate `cmd.batch_id` and begin sequential dispatch.
    ///
    /// # Transaction boundary
    ///
    /// Channel/questionnaire activation and the first attempt's `Ringing` +
    /// deadline are one repository transaction
    /// (`RoutingSessionRepository::start_dispatch`). The `DispatchStarted`
    /// event, caller progress, and the store ring notification all happen
    /// after commit, best-effort — none of them can undo the started batch.
    ///
    /// # Errors
    ///
    /// Propagates a [`kudicall_domain::error::DomainError`] if the
    /// repository write fails outright (not a domain-modeled outcome like
    /// `Expired`/`AlreadyTerminal`, which are returned as `Ok`).
    pub async fn execute(
        &self,
        cmd: StartBatchDispatchCommand,
    ) -> Result<StartBatchDispatchOutcome, UseCaseError> {
        let now = self.clock.now();
        let outcome = self
            .sessions
            .start_dispatch(
                cmd.batch_id,
                cmd.customer_id,
                &cmd.channel_id,
                &cmd.questionnaire,
                now,
                now + chrono::Duration::seconds(RING_TIMEOUT_SECONDS),
            )
            .await?;

        match outcome {
            StartDispatchWriteOutcome::Started { session, attempt } => {
                self.publish(
                    session.customer_id,
                    RoutingEvent::DispatchStarted {
                        batch_id: session.batch_id,
                        channel_id: cmd.channel_id,
                        queue_size: session.attempts.len() as u32,
                        revision: session.revision,
                    },
                )
                .await;
                self.dispatch_next.notify_ringing(&session, &attempt).await;
                Ok(StartBatchDispatchOutcome::Started {
                    session,
                    active_attempt: attempt,
                })
            }
            StartDispatchWriteOutcome::AlreadyActive { session } => {
                Ok(StartBatchDispatchOutcome::AlreadyActive { session })
            }
            StartDispatchWriteOutcome::Expired => Ok(StartBatchDispatchOutcome::Expired),
            StartDispatchWriteOutcome::AlreadyTerminal { status } => {
                Ok(StartBatchDispatchOutcome::AlreadyTerminal { status })
            }
            StartDispatchWriteOutcome::NoCandidates { session } => {
                Ok(StartBatchDispatchOutcome::NoCandidates { session })
            }
            StartDispatchWriteOutcome::NotFound => {
                Err(kudicall_domain::error::DomainError::RoutingSessionNotFound.into())
            }
        }
    }

    async fn publish(&self, user_id: UserId, event: RoutingEvent) {
        if let Err(error) = self.events.publish(user_id, event).await {
            tracing::warn!(%error, %user_id, "failed to publish routing event");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::{TimeZone, Utc};
    use kudicall_common::RoutingSessionId;
    use kudicall_common::{Clock, KeywordId, StoreId, TestClock, UserId, VendorQueueAttemptId};
    use kudicall_domain::calls::port::RoutingEvent;
    use kudicall_domain::calls::value_object::{
        BulkTarget, CallIntentType, FrequencyType, UrgencyLevel,
    };
    use kudicall_domain::calls::{CallType, Questionnaire, RoutingSession, RoutingSessionStatus};
    use kudicall_domain::error::DomainError;

    use super::{StartBatchDispatch, StartBatchDispatchCommand, StartBatchDispatchOutcome};
    use crate::error::UseCaseError;
    use crate::routing::testing::dependencies;

    fn clock() -> Arc<TestClock> {
        Arc::new(TestClock::new(
            Utc.timestamp_opt(1_700_000_000, 0).single().unwrap(),
        ))
    }

    fn questionnaire() -> Questionnaire {
        Questionnaire {
            intent_type: CallIntentType::ReadyToBuy,
            request_description: "a fixed test request".to_string(),
            urgency_level: UrgencyLevel::VeryUrgent,
            is_one_time: true,
            location_type: None,
            frequency_type: FrequencyType::Once,
            images: Vec::new(),
        }
    }

    fn preview(
        customer_id: UserId,
        attempt_count: u32,
        expires_at: chrono::DateTime<Utc>,
    ) -> RoutingSession {
        let attempts = (0..attempt_count)
            .map(|position| {
                kudicall_domain::calls::VendorQueueAttempt::new(
                    VendorQueueAttemptId::generate(),
                    StoreId::generate(),
                    position,
                    None,
                    None,
                    None,
                    None,
                    None,
                )
            })
            .collect();
        RoutingSession::preview(
            RoutingSessionId::generate(),
            customer_id,
            uuid::Uuid::new_v4(),
            BulkTarget::Keyword(KeywordId::generate()),
            CallType::Audio,
            attempts,
            expires_at,
            clock().now(),
        )
    }

    fn command(batch_id: uuid::Uuid, customer_id: UserId) -> StartBatchDispatchCommand {
        StartBatchDispatchCommand {
            batch_id,
            customer_id,
            channel_id: "channel-1".to_string(),
            questionnaire: questionnaire(),
        }
    }

    #[tokio::test]
    async fn starts_a_valid_preview_and_rings_only_position_zero() {
        let customer_id = UserId::generate();
        let session = preview(customer_id, 3, clock().now() + chrono::Duration::minutes(5));
        let batch_id = session.batch_id;
        let (deps, _state) = dependencies(clock());
        deps.sessions.create_preview(&session).await.unwrap();
        let use_case = StartBatchDispatch::new(
            deps.sessions,
            deps.stores,
            deps.team_members,
            deps.events,
            deps.clock,
        );

        let outcome = use_case
            .execute(command(batch_id, customer_id))
            .await
            .unwrap();

        let StartBatchDispatchOutcome::Started {
            session,
            active_attempt,
        } = outcome
        else {
            panic!("expected Started");
        };
        assert_eq!(session.status, RoutingSessionStatus::Ringing);
        assert_eq!(active_attempt.position, 0);
        assert_eq!(
            session
                .attempts
                .iter()
                .filter(|a| a.status == kudicall_domain::calls::VendorQueueStatus::Ringing)
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn activation_and_first_ring_share_one_atomic_repository_call() {
        // Activation (Previewed -> Ringing) is one session-level transition,
        // incrementing revision by exactly one; ringing the first attempt
        // only mutates the attempt, not a second session-level transition.
        // If these were two separate repository calls, a crash between them
        // could leave an activated session with nothing ringing -- this
        // pins the single-call shape that makes that impossible.
        let customer_id = UserId::generate();
        let session = preview(customer_id, 1, clock().now() + chrono::Duration::minutes(5));
        let batch_id = session.batch_id;
        let starting_revision = session.revision;
        let (deps, _state) = dependencies(clock());
        deps.sessions.create_preview(&session).await.unwrap();
        let use_case = StartBatchDispatch::new(
            deps.sessions,
            deps.stores,
            deps.team_members,
            deps.events,
            deps.clock,
        );

        let outcome = use_case
            .execute(command(batch_id, customer_id))
            .await
            .unwrap();

        let StartBatchDispatchOutcome::Started {
            session,
            active_attempt,
        } = outcome
        else {
            panic!("expected Started");
        };
        assert_eq!(session.revision, starting_revision + 1);
        assert_eq!(session.channel_id, Some("channel-1".to_string()));
        assert_eq!(
            active_attempt.status,
            kudicall_domain::calls::VendorQueueStatus::Ringing
        );
    }

    #[tokio::test]
    async fn an_expired_preview_is_not_mutated_or_notified() {
        let customer_id = UserId::generate();
        let session = preview(customer_id, 1, clock().now() - chrono::Duration::seconds(1));
        let batch_id = session.batch_id;
        let (deps, state) = dependencies(clock());
        deps.sessions.create_preview(&session).await.unwrap();
        let use_case = StartBatchDispatch::new(
            deps.sessions,
            deps.stores,
            deps.team_members,
            deps.events,
            deps.clock,
        );

        let outcome = use_case
            .execute(command(batch_id, customer_id))
            .await
            .unwrap();

        assert!(matches!(outcome, StartBatchDispatchOutcome::Expired));
        assert_eq!(
            state.sessions.lock().unwrap()[0].status,
            RoutingSessionStatus::Previewed
        );
        assert!(state.routing_events.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_wrong_owner_observes_not_found_semantics() {
        let session = preview(
            UserId::generate(),
            1,
            clock().now() + chrono::Duration::minutes(5),
        );
        let batch_id = session.batch_id;
        let (deps, _state) = dependencies(clock());
        deps.sessions.create_preview(&session).await.unwrap();
        let use_case = StartBatchDispatch::new(
            deps.sessions,
            deps.stores,
            deps.team_members,
            deps.events,
            deps.clock,
        );

        let error = use_case
            .execute(command(batch_id, UserId::generate()))
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            UseCaseError::Domain(DomainError::RoutingSessionNotFound)
        ));
    }

    #[tokio::test]
    async fn a_repeated_start_returns_existing_state_without_ringing_again() {
        let customer_id = UserId::generate();
        let session = preview(customer_id, 1, clock().now() + chrono::Duration::minutes(5));
        let batch_id = session.batch_id;
        let (deps, state) = dependencies(clock());
        deps.sessions.create_preview(&session).await.unwrap();
        let use_case = StartBatchDispatch::new(
            deps.sessions,
            deps.stores,
            deps.team_members,
            deps.events,
            deps.clock,
        );
        use_case
            .execute(command(batch_id, customer_id))
            .await
            .unwrap();
        let events_after_first_start = state.routing_events.lock().unwrap().len();

        let outcome = use_case
            .execute(command(batch_id, customer_id))
            .await
            .unwrap();

        assert!(matches!(
            outcome,
            StartBatchDispatchOutcome::AlreadyActive { .. }
        ));
        assert_eq!(
            state.routing_events.lock().unwrap().len(),
            events_after_first_start
        );
    }

    #[tokio::test]
    async fn a_terminal_batch_cannot_restart() {
        let customer_id = UserId::generate();
        let owner_id = UserId::generate();
        let session = preview(customer_id, 1, clock().now() + chrono::Duration::minutes(5));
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
        let use_case = StartBatchDispatch::new(
            deps.sessions,
            deps.stores,
            deps.team_members,
            deps.events,
            deps.clock,
        );

        let outcome = use_case
            .execute(command(batch_id, customer_id))
            .await
            .unwrap();

        assert!(matches!(
            outcome,
            StartBatchDispatchOutcome::AlreadyTerminal {
                status: RoutingSessionStatus::Connected
            }
        ));
    }

    #[tokio::test]
    async fn started_event_and_incoming_ring_are_published_after_commit() {
        let customer_id = UserId::generate();
        let owner_id = UserId::generate();
        let session = preview(customer_id, 1, clock().now() + chrono::Duration::minutes(5));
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
        let use_case = StartBatchDispatch::new(
            deps.sessions,
            deps.stores,
            deps.team_members,
            deps.events,
            deps.clock,
        );

        use_case
            .execute(command(batch_id, customer_id))
            .await
            .unwrap();

        let events = state.routing_events.lock().unwrap();
        assert!(events.iter().any(|(user_id, event)| *user_id == customer_id
            && matches!(event, RoutingEvent::DispatchStarted { .. })));
        assert!(events.iter().any(|(user_id, event)| *user_id == owner_id
            && matches!(event, RoutingEvent::IncomingRoutedCall { .. })));
    }

    struct FailingEventPublisher;

    #[async_trait::async_trait]
    impl kudicall_domain::calls::port::RoutingEventPublisher for FailingEventPublisher {
        async fn publish(&self, _user_id: UserId, _event: RoutingEvent) -> Result<(), DomainError> {
            Err(DomainError::Storage(
                "simulated transport failure".to_string(),
            ))
        }
    }

    #[tokio::test]
    async fn notification_failure_does_not_undo_the_started_batch() {
        let customer_id = UserId::generate();
        let session = preview(customer_id, 1, clock().now() + chrono::Duration::minutes(5));
        let batch_id = session.batch_id;
        let (deps, state) = dependencies(clock());
        deps.sessions.create_preview(&session).await.unwrap();
        let use_case = StartBatchDispatch::new(
            deps.sessions,
            deps.stores,
            deps.team_members,
            Arc::new(FailingEventPublisher),
            deps.clock,
        );

        let outcome = use_case
            .execute(command(batch_id, customer_id))
            .await
            .unwrap();

        assert!(matches!(outcome, StartBatchDispatchOutcome::Started { .. }));
        assert_eq!(
            state.sessions.lock().unwrap()[0].status,
            RoutingSessionStatus::Ringing
        );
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

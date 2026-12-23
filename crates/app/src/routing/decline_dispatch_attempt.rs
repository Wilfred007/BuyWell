//! [`DeclineDispatchAttempt`]: reject the active attempt and atomically
//! ring the next pending attempt or exhaust the session with a
//! deterministic reason. Mirrors `vendor_queue_service.rs:296-326`,
//! `sequential_routing_service.rs:354-371`, and the required ring-next
//! continuation in `call_control_handler.rs:359-370` plus
//! `sequential_routing_service.rs:110-327`.

use std::sync::Arc;

use kudicall_common::{Clock, UserId, VendorQueueAttemptId};
use kudicall_domain::calls::port::{
    AdvanceDispatchWriteOutcome, RoutingEventPublisher, RoutingSessionRepository,
};
use kudicall_domain::calls::{
    RoutingSession, RoutingSessionStatus, VendorQueueAttempt, VendorQueueStatus,
};
use kudicall_domain::commerce::{StoreRepository, StoreTeamMemberRepository};

use crate::error::UseCaseError;
use crate::routing::dispatch_next::DispatchNext;

/// The response window given to the next candidate. Mirrors legacy's
/// 25-second per-vendor ring timeout (owner-confirmed unchanged).
const RING_TIMEOUT_SECONDS: i64 = 25;

/// A request to decline one ringing/reviewing dispatch attempt.
pub struct DeclineDispatchAttemptCommand {
    /// Which attempt to decline.
    pub attempt_id: VendorQueueAttemptId,
    /// Who is declining.
    pub declining_user_id: UserId,
    /// An optional free-text reason.
    pub reason: Option<String>,
}

/// What declining produced.
pub enum DeclineDispatchAttemptOutcome {
    /// The prior attempt settled and the next attempt is now ringing.
    Advanced {
        /// The still-dispatching session.
        session: Box<RoutingSession>,
        /// The newly-ringing attempt.
        next_attempt: Box<VendorQueueAttempt>,
    },
    /// The prior attempt settled and no candidates remain.
    Exhausted {
        /// The now-terminal session.
        session: Box<RoutingSession>,
    },
    /// The attempt is not the one currently ringing/reviewing.
    Stale {
        /// The attempt's actual current status.
        status: VendorQueueStatus,
    },
    /// The owning session is not accepting a decline.
    SessionResolved {
        /// The session's actual current status.
        status: RoutingSessionStatus,
    },
    /// The actor does not belong to the attempt's store.
    NotAuthorized,
    /// No such attempt exists.
    NotFound,
}

/// Atomically settles a decline of one ringing dispatch attempt.
pub struct DeclineDispatchAttempt {
    sessions: Arc<dyn RoutingSessionRepository>,
    dispatch_next: DispatchNext,
    clock: Arc<dyn Clock>,
}

impl DeclineDispatchAttempt {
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
            dispatch_next: DispatchNext::new(stores, team_members, events),
            clock,
        }
    }

    /// Reject `cmd.attempt_id` and advance in one repository transaction.
    ///
    /// # Transaction boundary
    ///
    /// The repository performs authorization, the current-attempt check,
    /// rejection, and either ringing the next pending attempt or exhausting
    /// the session with a deterministic reason, all inside one atomic write
    /// (`RoutingSessionRepository::try_decline_and_advance`). The next-ring
    /// or exhaustion notification only happens after that commit,
    /// best-effort.
    ///
    /// # Errors
    ///
    /// Propagates a [`kudicall_domain::error::DomainError`] if the
    /// repository write fails outright.
    pub async fn execute(
        &self,
        cmd: DeclineDispatchAttemptCommand,
    ) -> Result<DeclineDispatchAttemptOutcome, UseCaseError> {
        let now = self.clock.now();
        let outcome = self
            .sessions
            .try_decline_and_advance(
                cmd.attempt_id,
                cmd.declining_user_id,
                cmd.reason.as_deref(),
                now,
                now + chrono::Duration::seconds(RING_TIMEOUT_SECONDS),
            )
            .await?;

        match outcome {
            AdvanceDispatchWriteOutcome::Advanced {
                session,
                next_attempt,
            } => {
                self.dispatch_next
                    .notify_ringing(&session, &next_attempt)
                    .await;
                Ok(DeclineDispatchAttemptOutcome::Advanced {
                    session,
                    next_attempt,
                })
            }
            AdvanceDispatchWriteOutcome::Exhausted { session } => {
                self.dispatch_next.notify_exhausted(&session).await;
                Ok(DeclineDispatchAttemptOutcome::Exhausted { session })
            }
            AdvanceDispatchWriteOutcome::AttemptResolved { status } => {
                Ok(DeclineDispatchAttemptOutcome::Stale { status })
            }
            AdvanceDispatchWriteOutcome::SessionResolved { status } => {
                Ok(DeclineDispatchAttemptOutcome::SessionResolved { status })
            }
            AdvanceDispatchWriteOutcome::NotAuthorized => {
                Ok(DeclineDispatchAttemptOutcome::NotAuthorized)
            }
            AdvanceDispatchWriteOutcome::NotDue { .. } => {
                // Only ever returned by the timeout path; unreachable here.
                Err(kudicall_domain::error::DomainError::Storage(
                    "decline path received a NotDue outcome, which only the timeout path produces"
                        .to_string(),
                )
                .into())
            }
            AdvanceDispatchWriteOutcome::NotFound => Ok(DeclineDispatchAttemptOutcome::NotFound),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::{TimeZone, Utc};
    use kudicall_common::RoutingSessionId;
    use kudicall_common::{Clock, KeywordId, StoreId, TestClock, UserId, VendorQueueAttemptId};
    use kudicall_domain::calls::port::StartDispatchWriteOutcome;
    use kudicall_domain::calls::value_object::{
        BulkTarget, CallIntentType, FrequencyType, TerminalReason, UrgencyLevel,
    };
    use kudicall_domain::calls::{
        CallType, Questionnaire, RoutingSession, RoutingSessionStatus, VendorQueueAttempt,
        VendorQueueStatus,
    };

    use super::{
        DeclineDispatchAttempt, DeclineDispatchAttemptCommand, DeclineDispatchAttemptOutcome,
    };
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

    fn preview(customer_id: UserId, attempt_count: u32) -> RoutingSession {
        let attempts = (0..attempt_count)
            .map(|position| {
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
            })
            .collect();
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

    struct Fixture {
        deps: crate::routing::testing::Dependencies,
        state: Arc<crate::routing::testing::State>,
        owner_id: UserId,
        attempt_id: VendorQueueAttemptId,
    }

    async fn started(attempt_count: u32) -> Fixture {
        let customer_id = UserId::generate();
        let session = preview(customer_id, attempt_count);
        let batch_id = session.batch_id;
        let (deps, state) = dependencies(clock());
        deps.sessions.create_preview(&session).await.unwrap();
        let outcome = deps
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
        let StartDispatchWriteOutcome::Started { attempt, .. } = outcome else {
            panic!("expected Started");
        };
        let owner_id = UserId::generate();
        state
            .stores
            .lock()
            .unwrap()
            .push(kudicall_domain::commerce::Store::new(
                attempt.store_id,
                owner_id,
                "S".to_string(),
                None,
                kudicall_domain::commerce::StoreType::Service,
                seven_day_hours(),
                clock().now(),
            ));
        Fixture {
            deps,
            state,
            owner_id,
            attempt_id: attempt.id,
        }
    }

    fn use_case(fx: &Fixture) -> DeclineDispatchAttempt {
        DeclineDispatchAttempt::new(
            fx.deps.sessions.clone(),
            fx.deps.stores.clone(),
            fx.deps.team_members.clone(),
            fx.deps.events.clone(),
            fx.deps.clock.clone(),
        )
    }

    #[tokio::test]
    async fn decline_marks_ring_end_clears_deadline_and_preserves_reason() {
        let fx = started(2).await;
        let use_case = use_case(&fx);

        use_case
            .execute(DeclineDispatchAttemptCommand {
                attempt_id: fx.attempt_id,
                declining_user_id: fx.owner_id,
                reason: Some("busy".to_string()),
            })
            .await
            .unwrap();

        let session = fx.state.sessions.lock().unwrap()[0].clone();
        let declined = session
            .attempts
            .iter()
            .find(|a| a.id == fx.attempt_id)
            .unwrap();
        assert_eq!(declined.status, VendorQueueStatus::Rejected);
        assert_eq!(declined.reason, Some("busy".to_string()));
        assert!(declined.ring_ended_at.is_some());
        assert_eq!(declined.timeout_expires_at, None);
    }

    #[tokio::test]
    async fn decline_advances_to_exactly_the_next_position() {
        let fx = started(3).await;
        let use_case = use_case(&fx);

        let outcome = use_case
            .execute(DeclineDispatchAttemptCommand {
                attempt_id: fx.attempt_id,
                declining_user_id: fx.owner_id,
                reason: None,
            })
            .await
            .unwrap();

        let DeclineDispatchAttemptOutcome::Advanced { next_attempt, .. } = outcome else {
            panic!("expected Advanced");
        };
        assert_eq!(next_attempt.position, 1);
        assert_eq!(next_attempt.status, VendorQueueStatus::Ringing);
    }

    #[tokio::test]
    async fn decline_from_reviewing_returns_session_to_ringing_for_next_attempt() {
        let fx = started(2).await;
        fx.deps
            .sessions
            .try_mark_reviewing(fx.attempt_id, fx.owner_id, clock().now())
            .await
            .unwrap();
        let use_case = use_case(&fx);

        let outcome = use_case
            .execute(DeclineDispatchAttemptCommand {
                attempt_id: fx.attempt_id,
                declining_user_id: fx.owner_id,
                reason: None,
            })
            .await
            .unwrap();

        let DeclineDispatchAttemptOutcome::Advanced { session, .. } = outcome else {
            panic!("expected Advanced");
        };
        assert_eq!(session.status, RoutingSessionStatus::Ringing);
    }

    #[tokio::test]
    async fn last_all_declined_attempt_exhausts_with_all_declined() {
        let fx = started(1).await;
        let use_case = use_case(&fx);

        let outcome = use_case
            .execute(DeclineDispatchAttemptCommand {
                attempt_id: fx.attempt_id,
                declining_user_id: fx.owner_id,
                reason: None,
            })
            .await
            .unwrap();

        let DeclineDispatchAttemptOutcome::Exhausted { session } = outcome else {
            panic!("expected Exhausted");
        };
        assert_eq!(session.status, RoutingSessionStatus::Exhausted);
        assert_eq!(session.terminal_reason, Some(TerminalReason::AllDeclined));
    }

    #[tokio::test]
    async fn decline_after_prior_timeout_exhausts_with_mixed() {
        let fx = started(2).await;
        let after_deadline = clock().now() + chrono::Duration::seconds(26);
        let outcome = fx
            .deps
            .sessions
            .try_timeout_and_advance(
                fx.attempt_id,
                after_deadline,
                after_deadline + chrono::Duration::seconds(25),
            )
            .await
            .unwrap();
        let kudicall_domain::calls::port::AdvanceDispatchWriteOutcome::Advanced {
            next_attempt,
            ..
        } = outcome
        else {
            panic!("expected Advanced");
        };
        let second_store_id = next_attempt.store_id;
        fx.state
            .stores
            .lock()
            .unwrap()
            .push(kudicall_domain::commerce::Store::new(
                second_store_id,
                fx.owner_id,
                "S2".to_string(),
                None,
                kudicall_domain::commerce::StoreType::Service,
                seven_day_hours(),
                clock().now(),
            ));
        let use_case = use_case(&fx);

        let outcome = use_case
            .execute(DeclineDispatchAttemptCommand {
                attempt_id: next_attempt.id,
                declining_user_id: fx.owner_id,
                reason: None,
            })
            .await
            .unwrap();

        let DeclineDispatchAttemptOutcome::Exhausted { session } = outcome else {
            panic!("expected Exhausted");
        };
        assert_eq!(session.terminal_reason, Some(TerminalReason::Mixed));
    }

    #[tokio::test]
    async fn different_store_member_is_not_authorized() {
        let fx = started(1).await;
        let use_case = use_case(&fx);

        let outcome = use_case
            .execute(DeclineDispatchAttemptCommand {
                attempt_id: fx.attempt_id,
                declining_user_id: UserId::generate(),
                reason: None,
            })
            .await
            .unwrap();

        assert!(matches!(
            outcome,
            DeclineDispatchAttemptOutcome::NotAuthorized
        ));
    }

    #[tokio::test]
    async fn duplicate_decline_is_stale_and_does_not_advance_twice() {
        let fx = started(3).await;
        let use_case = use_case(&fx);
        use_case
            .execute(DeclineDispatchAttemptCommand {
                attempt_id: fx.attempt_id,
                declining_user_id: fx.owner_id,
                reason: None,
            })
            .await
            .unwrap();

        let outcome = use_case
            .execute(DeclineDispatchAttemptCommand {
                attempt_id: fx.attempt_id,
                declining_user_id: fx.owner_id,
                reason: None,
            })
            .await
            .unwrap();

        assert!(matches!(
            outcome,
            DeclineDispatchAttemptOutcome::Stale {
                status: VendorQueueStatus::Rejected
            }
        ));
        let session = fx.state.sessions.lock().unwrap()[0].clone();
        assert_eq!(session.current_vendor_position, 1);
    }

    #[tokio::test]
    async fn next_ring_and_exhausted_notifications_follow_commit_best_effort() {
        let fx = started(1).await;
        let use_case = use_case(&fx);

        use_case
            .execute(DeclineDispatchAttemptCommand {
                attempt_id: fx.attempt_id,
                declining_user_id: fx.owner_id,
                reason: None,
            })
            .await
            .unwrap();

        let events = fx.state.routing_events.lock().unwrap();
        assert!(events.iter().any(|(_, event)| matches!(
            event,
            kudicall_domain::calls::port::RoutingEvent::DispatchFailed { .. }
        )));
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

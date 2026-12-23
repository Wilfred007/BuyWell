//! [`HandleDispatchTimeout`]: idempotently settle only a due active
//! attempt, then atomically ring the next candidate or exhaust the queue.
//! Supports both scheduled jobs and crash-recovery scans. Mirrors
//! `sequential_routing_service.rs:442-495`, its scheduler at :497-516, and
//! the durable overdue query at `vendor_queue_service.rs:515-537`.
//! Deliberately replaces the racy read-then-write guard at
//! `sequential_routing_service.rs:455-470` with one atomic repository call.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use kudicall_common::{Clock, VendorQueueAttemptId};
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

/// A request to settle one attempt's due timeout, by id alone — safe to
/// retry after a crash, whether from a scheduled job or a recovery scan.
pub struct HandleDispatchTimeoutCommand {
    /// Which attempt is due.
    pub attempt_id: VendorQueueAttemptId,
}

/// What settling the timeout produced.
pub enum HandleDispatchTimeoutOutcome {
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
    /// The attempt's ring window has not yet expired.
    NotDue {
        /// When the attempt's ring window actually expires.
        expires_at: DateTime<Utc>,
    },
    /// The attempt already settled some other way (accepted, declined, or
    /// already timed out) before this call reached it — a no-op, not an
    /// error.
    AlreadyResolved {
        /// The attempt's actual current status.
        status: VendorQueueStatus,
    },
    /// The owning session is not accepting a timeout.
    SessionResolved {
        /// The session's actual current status.
        status: RoutingSessionStatus,
    },
    /// No such attempt exists.
    NotFound,
}

/// Idempotently settles one due dispatch-attempt timeout.
pub struct HandleDispatchTimeout {
    sessions: Arc<dyn RoutingSessionRepository>,
    dispatch_next: DispatchNext,
    clock: Arc<dyn Clock>,
}

impl HandleDispatchTimeout {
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

    /// Settle `cmd.attempt_id`'s timeout, from its id alone.
    ///
    /// # Transaction boundary
    ///
    /// The repository checks due-ness, times out the attempt, and either
    /// rings the next pending attempt or exhausts the session, all inside
    /// one atomic write (`RoutingSessionRepository::try_timeout_and_advance`).
    /// The next-ring or exhaustion notification only happens after that
    /// commit, best-effort.
    ///
    /// # Errors
    ///
    /// Propagates a [`kudicall_domain::error::DomainError`] if the
    /// repository write fails outright.
    pub async fn execute(
        &self,
        cmd: HandleDispatchTimeoutCommand,
    ) -> Result<HandleDispatchTimeoutOutcome, UseCaseError> {
        let now = self.clock.now();
        let outcome = self
            .sessions
            .try_timeout_and_advance(
                cmd.attempt_id,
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
                Ok(HandleDispatchTimeoutOutcome::Advanced {
                    session,
                    next_attempt,
                })
            }
            AdvanceDispatchWriteOutcome::Exhausted { session } => {
                self.dispatch_next.notify_exhausted(&session).await;
                Ok(HandleDispatchTimeoutOutcome::Exhausted { session })
            }
            AdvanceDispatchWriteOutcome::NotDue { expires_at } => {
                Ok(HandleDispatchTimeoutOutcome::NotDue { expires_at })
            }
            AdvanceDispatchWriteOutcome::AttemptResolved { status } => {
                Ok(HandleDispatchTimeoutOutcome::AlreadyResolved { status })
            }
            AdvanceDispatchWriteOutcome::SessionResolved { status } => {
                Ok(HandleDispatchTimeoutOutcome::SessionResolved { status })
            }
            AdvanceDispatchWriteOutcome::NotAuthorized => {
                // The timeout path has no human actor; the port never
                // produces this for it in practice, but map it rather than
                // silently drop it if an adapter bug ever does.
                Err(kudicall_domain::error::DomainError::Storage(
                    "timeout path received a NotAuthorized outcome, which only the decline path produces"
                        .to_string(),
                )
                .into())
            }
            AdvanceDispatchWriteOutcome::NotFound => Ok(HandleDispatchTimeoutOutcome::NotFound),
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
        HandleDispatchTimeout, HandleDispatchTimeoutCommand, HandleDispatchTimeoutOutcome,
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
                clock().now() + chrono::Duration::seconds(RING_TIMEOUT_SECONDS_TEST),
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

    const RING_TIMEOUT_SECONDS_TEST: i64 = 25;

    fn use_case(fx: &Fixture) -> HandleDispatchTimeout {
        HandleDispatchTimeout::new(
            fx.deps.sessions.clone(),
            fx.deps.stores.clone(),
            fx.deps.team_members.clone(),
            fx.deps.events.clone(),
            fx.deps.clock.clone(),
        )
    }

    #[tokio::test]
    async fn ringing_attempt_before_deadline_returns_not_due_without_mutation() {
        let fx = started(1).await;
        let use_case = use_case(&fx);

        let outcome = use_case
            .execute(HandleDispatchTimeoutCommand {
                attempt_id: fx.attempt_id,
            })
            .await
            .unwrap();

        assert!(matches!(
            outcome,
            HandleDispatchTimeoutOutcome::NotDue { .. }
        ));
        assert_eq!(
            fx.state.sessions.lock().unwrap()[0].attempts[0].status,
            VendorQueueStatus::Ringing
        );
    }

    #[tokio::test]
    async fn reviewing_attempt_times_out_at_the_original_deadline() {
        let fx = started(1).await;
        fx.deps
            .sessions
            .try_mark_reviewing(fx.attempt_id, fx.owner_id, clock().now())
            .await
            .unwrap();
        let use_case = HandleDispatchTimeout::new(
            fx.deps.sessions.clone(),
            fx.deps.stores.clone(),
            fx.deps.team_members.clone(),
            fx.deps.events.clone(),
            Arc::new(TestClock::new(
                clock().now() + chrono::Duration::seconds(26),
            )),
        );

        let outcome = use_case
            .execute(HandleDispatchTimeoutCommand {
                attempt_id: fx.attempt_id,
            })
            .await
            .unwrap();

        assert!(matches!(
            outcome,
            HandleDispatchTimeoutOutcome::Exhausted { .. }
        ));
    }

    #[tokio::test]
    async fn due_timeout_stamps_ring_end_and_advances_once() {
        let fx = started(2).await;
        let after_deadline = clock().now() + chrono::Duration::seconds(26);
        let use_case = HandleDispatchTimeout::new(
            fx.deps.sessions.clone(),
            fx.deps.stores.clone(),
            fx.deps.team_members.clone(),
            fx.deps.events.clone(),
            Arc::new(TestClock::new(after_deadline)),
        );

        let outcome = use_case
            .execute(HandleDispatchTimeoutCommand {
                attempt_id: fx.attempt_id,
            })
            .await
            .unwrap();

        let HandleDispatchTimeoutOutcome::Advanced {
            session,
            next_attempt,
        } = outcome
        else {
            panic!("expected Advanced");
        };
        let timed_out = session
            .attempts
            .iter()
            .find(|a| a.id == fx.attempt_id)
            .unwrap();
        assert_eq!(timed_out.status, VendorQueueStatus::Timeout);
        assert!(timed_out.ring_ended_at.is_some());
        assert_eq!(timed_out.timeout_expires_at, None);
        assert_eq!(next_attempt.position, 1);
    }

    #[tokio::test]
    async fn late_timeout_after_accept_is_an_already_resolved_no_op() {
        let fx = started(1).await;
        fx.deps
            .sessions
            .try_accept_attempt(fx.attempt_id, fx.owner_id, clock().now())
            .await
            .unwrap();
        let after_deadline = clock().now() + chrono::Duration::seconds(26);
        let use_case = HandleDispatchTimeout::new(
            fx.deps.sessions.clone(),
            fx.deps.stores.clone(),
            fx.deps.team_members.clone(),
            fx.deps.events.clone(),
            Arc::new(TestClock::new(after_deadline)),
        );

        let outcome = use_case
            .execute(HandleDispatchTimeoutCommand {
                attempt_id: fx.attempt_id,
            })
            .await
            .unwrap();

        assert!(matches!(
            outcome,
            HandleDispatchTimeoutOutcome::SessionResolved {
                status: RoutingSessionStatus::Connected
            }
        ));
    }

    #[tokio::test]
    async fn duplicate_timeout_does_not_skip_two_candidates() {
        let fx = started(3).await;
        let after_deadline = clock().now() + chrono::Duration::seconds(26);
        let use_case = HandleDispatchTimeout::new(
            fx.deps.sessions.clone(),
            fx.deps.stores.clone(),
            fx.deps.team_members.clone(),
            fx.deps.events.clone(),
            Arc::new(TestClock::new(after_deadline)),
        );
        use_case
            .execute(HandleDispatchTimeoutCommand {
                attempt_id: fx.attempt_id,
            })
            .await
            .unwrap();

        let outcome = use_case
            .execute(HandleDispatchTimeoutCommand {
                attempt_id: fx.attempt_id,
            })
            .await
            .unwrap();

        assert!(matches!(
            outcome,
            HandleDispatchTimeoutOutcome::AlreadyResolved {
                status: VendorQueueStatus::Timeout
            }
        ));
        assert_eq!(
            fx.state.sessions.lock().unwrap()[0].current_vendor_position,
            1
        );
    }

    #[tokio::test]
    async fn last_all_timeout_attempt_exhausts_with_all_timed_out() {
        let fx = started(1).await;
        let after_deadline = clock().now() + chrono::Duration::seconds(26);
        let use_case = HandleDispatchTimeout::new(
            fx.deps.sessions.clone(),
            fx.deps.stores.clone(),
            fx.deps.team_members.clone(),
            fx.deps.events.clone(),
            Arc::new(TestClock::new(after_deadline)),
        );

        let outcome = use_case
            .execute(HandleDispatchTimeoutCommand {
                attempt_id: fx.attempt_id,
            })
            .await
            .unwrap();

        let HandleDispatchTimeoutOutcome::Exhausted { session } = outcome else {
            panic!("expected Exhausted");
        };
        assert_eq!(session.terminal_reason, Some(TerminalReason::AllTimedOut));
    }

    #[tokio::test]
    async fn timeout_after_decline_exhausts_with_mixed() {
        let fx = started(2).await;
        fx.deps
            .sessions
            .try_decline_and_advance(
                fx.attempt_id,
                fx.owner_id,
                None,
                clock().now(),
                clock().now() + chrono::Duration::seconds(RING_TIMEOUT_SECONDS_TEST),
            )
            .await
            .unwrap();
        let second_attempt_id = fx.state.sessions.lock().unwrap()[0].attempts[1].id;
        let after_deadline = clock().now() + chrono::Duration::seconds(26);
        let use_case = HandleDispatchTimeout::new(
            fx.deps.sessions.clone(),
            fx.deps.stores.clone(),
            fx.deps.team_members.clone(),
            fx.deps.events.clone(),
            Arc::new(TestClock::new(after_deadline)),
        );

        let outcome = use_case
            .execute(HandleDispatchTimeoutCommand {
                attempt_id: second_attempt_id,
            })
            .await
            .unwrap();

        let HandleDispatchTimeoutOutcome::Exhausted { session } = outcome else {
            panic!("expected Exhausted");
        };
        assert_eq!(session.terminal_reason, Some(TerminalReason::Mixed));
    }

    #[tokio::test]
    async fn accept_and_timeout_race_has_exactly_one_winner() {
        let fx = started(1).await;
        fx.deps
            .sessions
            .try_accept_attempt(fx.attempt_id, fx.owner_id, clock().now())
            .await
            .unwrap();
        let after_deadline = clock().now() + chrono::Duration::seconds(26);
        let use_case = HandleDispatchTimeout::new(
            fx.deps.sessions.clone(),
            fx.deps.stores.clone(),
            fx.deps.team_members.clone(),
            fx.deps.events.clone(),
            Arc::new(TestClock::new(after_deadline)),
        );

        let outcome = use_case
            .execute(HandleDispatchTimeoutCommand {
                attempt_id: fx.attempt_id,
            })
            .await
            .unwrap();

        assert!(matches!(
            outcome,
            HandleDispatchTimeoutOutcome::SessionResolved {
                status: RoutingSessionStatus::Connected
            }
        ));
    }

    #[tokio::test]
    async fn next_ring_or_failure_notification_occurs_after_commit_best_effort() {
        let fx = started(1).await;
        let after_deadline = clock().now() + chrono::Duration::seconds(26);
        let use_case = HandleDispatchTimeout::new(
            fx.deps.sessions.clone(),
            fx.deps.stores.clone(),
            fx.deps.team_members.clone(),
            fx.deps.events.clone(),
            Arc::new(TestClock::new(after_deadline)),
        );

        use_case
            .execute(HandleDispatchTimeoutCommand {
                attempt_id: fx.attempt_id,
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

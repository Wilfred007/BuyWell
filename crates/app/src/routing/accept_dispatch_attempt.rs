//! [`AcceptDispatchAttempt`]: let an eligible member of the currently-rung
//! store win exactly once, atomically connect the session, skip the
//! remaining candidates, and publish acceptance after commit. Mirrors
//! legacy `vendor_queue_service.rs:257-294`,
//! `routing_session_service.rs:201-228`,
//! `sequential_routing_service.rs:329-352`, and the caller/team
//! notification intent at `call_control_handler.rs:101-158`.

use std::sync::Arc;

use kudicall_common::{Clock, UserId, VendorQueueAttemptId};
use kudicall_domain::calls::port::{
    AcceptAttemptWriteOutcome, RoutingEvent, RoutingEventPublisher, RoutingSessionRepository,
};
use kudicall_domain::calls::{
    RoutingSession, RoutingSessionStatus, VendorQueueAttempt, VendorQueueStatus,
};

use crate::error::UseCaseError;

/// A request to accept one ringing/reviewing dispatch attempt.
pub struct AcceptDispatchAttemptCommand {
    /// Which attempt to accept.
    pub attempt_id: VendorQueueAttemptId,
    /// Who is accepting.
    pub accepting_user_id: UserId,
}

/// What accepting produced.
pub enum AcceptDispatchAttemptOutcome {
    /// This actor won the atomic accept race.
    Accepted {
        /// The now-connected session.
        session: Box<RoutingSession>,
        /// The accepted attempt.
        attempt: Box<VendorQueueAttempt>,
    },
    /// This actor had already accepted this attempt on an earlier request.
    AlreadyAcceptedBySelf {
        /// The already-connected session.
        session: Box<RoutingSession>,
        /// The already-accepted attempt.
        attempt: Box<VendorQueueAttempt>,
    },
    /// Someone else accepted this attempt first.
    AcceptedByOther {
        /// Who won.
        accepted_by: UserId,
    },
    /// The attempt is not the one currently ringing/reviewing.
    Stale {
        /// The attempt's actual current status.
        status: VendorQueueStatus,
    },
    /// The owning session is not accepting attempts.
    SessionResolved {
        /// The session's actual current status.
        status: RoutingSessionStatus,
    },
    /// The actor does not belong to the attempt's store.
    NotAuthorized,
    /// No such attempt exists.
    NotFound,
}

/// Atomically settles acceptance of one ringing dispatch attempt.
pub struct AcceptDispatchAttempt {
    sessions: Arc<dyn RoutingSessionRepository>,
    events: Arc<dyn RoutingEventPublisher>,
    clock: Arc<dyn Clock>,
}

impl AcceptDispatchAttempt {
    /// Build the use case.
    pub fn new(
        sessions: Arc<dyn RoutingSessionRepository>,
        events: Arc<dyn RoutingEventPublisher>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            sessions,
            events,
            clock,
        }
    }

    /// Atomically settle acceptance of `cmd.attempt_id`.
    ///
    /// # Transaction boundary
    ///
    /// The repository performs authorization, the current-attempt check,
    /// connection, and skipping every remaining pending attempt inside one
    /// atomic write (`RoutingSessionRepository::try_accept_attempt`).
    /// `DispatchAccepted` publishes only after that commit, and only for
    /// the actual winner — `AlreadyAcceptedBySelf` does not re-publish.
    /// LiveKit token minting is not part of this race; it belongs to
    /// D1/C after a successful receipt.
    ///
    /// # Errors
    ///
    /// Propagates a [`kudicall_domain::error::DomainError`] if the
    /// repository write fails outright.
    pub async fn execute(
        &self,
        cmd: AcceptDispatchAttemptCommand,
    ) -> Result<AcceptDispatchAttemptOutcome, UseCaseError> {
        let outcome = self
            .sessions
            .try_accept_attempt(cmd.attempt_id, cmd.accepting_user_id, self.clock.now())
            .await?;

        match outcome {
            AcceptAttemptWriteOutcome::Accepted { session, attempt } => {
                self.publish(&session, &attempt, cmd.accepting_user_id)
                    .await;
                Ok(AcceptDispatchAttemptOutcome::Accepted { session, attempt })
            }
            AcceptAttemptWriteOutcome::AlreadyAcceptedBySelf { session, attempt } => {
                Ok(AcceptDispatchAttemptOutcome::AlreadyAcceptedBySelf { session, attempt })
            }
            AcceptAttemptWriteOutcome::AcceptedByOther { accepted_by } => {
                Ok(AcceptDispatchAttemptOutcome::AcceptedByOther { accepted_by })
            }
            AcceptAttemptWriteOutcome::AttemptResolved { status } => {
                Ok(AcceptDispatchAttemptOutcome::Stale { status })
            }
            AcceptAttemptWriteOutcome::SessionResolved { status } => {
                Ok(AcceptDispatchAttemptOutcome::SessionResolved { status })
            }
            AcceptAttemptWriteOutcome::NotAuthorized => {
                Ok(AcceptDispatchAttemptOutcome::NotAuthorized)
            }
            AcceptAttemptWriteOutcome::NotFound => Ok(AcceptDispatchAttemptOutcome::NotFound),
        }
    }

    async fn publish(
        &self,
        session: &RoutingSession,
        attempt: &VendorQueueAttempt,
        accepted_by: UserId,
    ) {
        let Some(channel_id) = session.channel_id.clone() else {
            tracing::warn!(session_id = %session.id, "accepted session has no channel_id");
            return;
        };
        if let Err(error) = self
            .events
            .publish(
                session.customer_id,
                RoutingEvent::DispatchAccepted {
                    batch_id: session.batch_id,
                    channel_id,
                    attempt_id: attempt.id,
                    accepted_by,
                    revision: session.revision,
                },
            )
            .await
        {
            tracing::warn!(%error, "failed to publish routing dispatch-accepted event");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::{TimeZone, Utc};
    use kudicall_common::RoutingSessionId;
    use kudicall_common::{Clock, KeywordId, StoreId, TestClock, UserId, VendorQueueAttemptId};
    use kudicall_domain::calls::port::{RoutingEvent, StartDispatchWriteOutcome};
    use kudicall_domain::calls::value_object::{
        BulkTarget, CallIntentType, FrequencyType, UrgencyLevel,
    };
    use kudicall_domain::calls::{
        CallType, Questionnaire, RoutingSession, RoutingSessionStatus, VendorQueueAttempt,
        VendorQueueStatus,
    };

    use super::{
        AcceptDispatchAttempt, AcceptDispatchAttemptCommand, AcceptDispatchAttemptOutcome,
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

    #[tokio::test]
    async fn ringing_attempt_accepts_without_reviewing_first() {
        let fx = started(1).await;
        let use_case = AcceptDispatchAttempt::new(fx.deps.sessions, fx.deps.events, fx.deps.clock);

        let outcome = use_case
            .execute(AcceptDispatchAttemptCommand {
                attempt_id: fx.attempt_id,
                accepting_user_id: fx.owner_id,
            })
            .await
            .unwrap();

        assert!(matches!(
            outcome,
            AcceptDispatchAttemptOutcome::Accepted { .. }
        ));
    }

    #[tokio::test]
    async fn reviewing_attempt_accepts() {
        let fx = started(1).await;
        fx.deps
            .sessions
            .try_mark_reviewing(fx.attempt_id, fx.owner_id, clock().now())
            .await
            .unwrap();
        let use_case = AcceptDispatchAttempt::new(fx.deps.sessions, fx.deps.events, fx.deps.clock);

        let outcome = use_case
            .execute(AcceptDispatchAttemptCommand {
                attempt_id: fx.attempt_id,
                accepting_user_id: fx.owner_id,
            })
            .await
            .unwrap();

        assert!(matches!(
            outcome,
            AcceptDispatchAttemptOutcome::Accepted { .. }
        ));
    }

    #[tokio::test]
    async fn first_eligible_team_member_connects_session_and_records_actor() {
        let fx = started(1).await;
        let use_case = AcceptDispatchAttempt::new(fx.deps.sessions, fx.deps.events, fx.deps.clock);

        let outcome = use_case
            .execute(AcceptDispatchAttemptCommand {
                attempt_id: fx.attempt_id,
                accepting_user_id: fx.owner_id,
            })
            .await
            .unwrap();

        let AcceptDispatchAttemptOutcome::Accepted { session, attempt } = outcome else {
            panic!("expected Accepted");
        };
        assert_eq!(session.status, RoutingSessionStatus::Connected);
        assert_eq!(session.accepted_attempt_id, Some(fx.attempt_id));
        assert_eq!(attempt.accepted_by_user_id, Some(fx.owner_id));
    }

    #[tokio::test]
    async fn remaining_pending_attempts_are_skipped_atomically() {
        let fx = started(3).await;
        let use_case = AcceptDispatchAttempt::new(fx.deps.sessions, fx.deps.events, fx.deps.clock);

        let outcome = use_case
            .execute(AcceptDispatchAttemptCommand {
                attempt_id: fx.attempt_id,
                accepting_user_id: fx.owner_id,
            })
            .await
            .unwrap();

        let AcceptDispatchAttemptOutcome::Accepted { session, .. } = outcome else {
            panic!("expected Accepted");
        };
        assert!(session
            .attempts
            .iter()
            .filter(|a| a.id != fx.attempt_id)
            .all(|a| a.status == VendorQueueStatus::Skipped));
    }

    #[tokio::test]
    async fn same_actor_retry_is_idempotent_and_does_not_republish() {
        let fx = started(1).await;
        let use_case = AcceptDispatchAttempt::new(fx.deps.sessions, fx.deps.events, fx.deps.clock);
        use_case
            .execute(AcceptDispatchAttemptCommand {
                attempt_id: fx.attempt_id,
                accepting_user_id: fx.owner_id,
            })
            .await
            .unwrap();
        let events_after_first = fx.state.routing_events.lock().unwrap().len();

        let outcome = use_case
            .execute(AcceptDispatchAttemptCommand {
                attempt_id: fx.attempt_id,
                accepting_user_id: fx.owner_id,
            })
            .await
            .unwrap();

        assert!(matches!(
            outcome,
            AcceptDispatchAttemptOutcome::AlreadyAcceptedBySelf { .. }
        ));
        assert_eq!(
            fx.state.routing_events.lock().unwrap().len(),
            events_after_first
        );
    }

    #[tokio::test]
    async fn second_actor_loses_with_accepted_by_other() {
        let fx = started(1).await;
        let loser_id = UserId::generate();
        fx.state.team_members.lock().unwrap().push(
            kudicall_domain::commerce::StoreTeamMember::new(
                fx.state.sessions.lock().unwrap()[0].attempts[0].store_id,
                loser_id,
                kudicall_domain::commerce::TeamRole::Staff,
                clock().now(),
            ),
        );
        let use_case = AcceptDispatchAttempt::new(fx.deps.sessions, fx.deps.events, fx.deps.clock);
        use_case
            .execute(AcceptDispatchAttemptCommand {
                attempt_id: fx.attempt_id,
                accepting_user_id: fx.owner_id,
            })
            .await
            .unwrap();

        let outcome = use_case
            .execute(AcceptDispatchAttemptCommand {
                attempt_id: fx.attempt_id,
                accepting_user_id: loser_id,
            })
            .await
            .unwrap();

        assert!(matches!(
            outcome,
            AcceptDispatchAttemptOutcome::AcceptedByOther {
                accepted_by
            } if accepted_by == fx.owner_id
        ));
    }

    #[tokio::test]
    async fn member_of_a_different_store_is_not_authorized() {
        let fx = started(1).await;
        let use_case = AcceptDispatchAttempt::new(fx.deps.sessions, fx.deps.events, fx.deps.clock);

        let outcome = use_case
            .execute(AcceptDispatchAttemptCommand {
                attempt_id: fx.attempt_id,
                accepting_user_id: UserId::generate(),
            })
            .await
            .unwrap();

        assert!(matches!(
            outcome,
            AcceptDispatchAttemptOutcome::NotAuthorized
        ));
    }

    #[tokio::test]
    async fn timeout_and_accept_race_has_exactly_one_winner() {
        let fx = started(2).await;
        let after_deadline = clock().now() + chrono::Duration::seconds(26);
        fx.deps
            .sessions
            .try_timeout_and_advance(
                fx.attempt_id,
                after_deadline,
                after_deadline + chrono::Duration::seconds(25),
            )
            .await
            .unwrap();
        let use_case = AcceptDispatchAttempt::new(fx.deps.sessions, fx.deps.events, fx.deps.clock);

        let outcome = use_case
            .execute(AcceptDispatchAttemptCommand {
                attempt_id: fx.attempt_id,
                accepting_user_id: fx.owner_id,
            })
            .await
            .unwrap();

        assert!(matches!(
            outcome,
            AcceptDispatchAttemptOutcome::Stale {
                status: VendorQueueStatus::Timeout
            }
        ));
    }

    #[tokio::test]
    async fn accepted_event_is_after_commit_and_best_effort() {
        let fx = started(1).await;
        let use_case = AcceptDispatchAttempt::new(fx.deps.sessions, fx.deps.events, fx.deps.clock);

        use_case
            .execute(AcceptDispatchAttemptCommand {
                attempt_id: fx.attempt_id,
                accepting_user_id: fx.owner_id,
            })
            .await
            .unwrap();

        let events = fx.state.routing_events.lock().unwrap();
        assert!(events.iter().any(|(user_id, event)| {
            matches!(event, RoutingEvent::DispatchAccepted { accepted_by, .. } if *accepted_by == fx.owner_id)
                && *user_id != fx.owner_id
        }));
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

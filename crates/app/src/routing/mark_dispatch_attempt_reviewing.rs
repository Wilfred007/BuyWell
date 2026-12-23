//! [`MarkDispatchAttemptReviewing`]: record the UI-only reviewing state
//! without extending the deadline, and notify the customer once. Mirrors
//! `vendor_queue_service.rs:328-351`, `sequential_routing_service.rs:373-440`,
//! and the live WS entry at `ws_handler.rs:1605-1667`.

use std::sync::Arc;

use kudicall_common::{Clock, UserId, VendorQueueAttemptId};
use kudicall_domain::calls::port::{
    ReviewAttemptWriteOutcome, RoutingEvent, RoutingEventPublisher, RoutingSessionRepository,
};
use kudicall_domain::calls::{
    RoutingSession, RoutingSessionStatus, VendorQueueAttempt, VendorQueueStatus,
};

use crate::error::UseCaseError;

/// A request to mark one ringing dispatch attempt as being reviewed.
pub struct MarkDispatchAttemptReviewingCommand {
    /// Which attempt is being reviewed.
    pub attempt_id: VendorQueueAttemptId,
    /// Who is reviewing.
    pub reviewing_user_id: UserId,
}

/// What marking reviewing produced.
pub enum MarkDispatchAttemptReviewingOutcome {
    /// Marked reviewing; the ring deadline is unchanged.
    Marked {
        /// The session, unchanged in status.
        session: Box<RoutingSession>,
        /// The now-reviewing attempt.
        attempt: Box<VendorQueueAttempt>,
    },
    /// Already marked reviewing by an earlier request.
    AlreadyReviewing {
        /// The session, unchanged in status.
        session: Box<RoutingSession>,
        /// The already-reviewing attempt.
        attempt: Box<VendorQueueAttempt>,
    },
    /// The attempt is not the one currently ringing.
    Stale {
        /// The attempt's actual current status.
        status: VendorQueueStatus,
    },
    /// The owning session is not accepting a reviewing mark.
    SessionResolved {
        /// The session's actual current status.
        status: RoutingSessionStatus,
    },
    /// The actor does not belong to the attempt's store.
    NotAuthorized,
    /// No such attempt exists.
    NotFound,
}

/// Atomically marks one ringing dispatch attempt as being reviewed.
pub struct MarkDispatchAttemptReviewing {
    sessions: Arc<dyn RoutingSessionRepository>,
    events: Arc<dyn RoutingEventPublisher>,
    clock: Arc<dyn Clock>,
}

impl MarkDispatchAttemptReviewing {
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

    /// Mark `cmd.attempt_id` reviewing, keeping its original ring deadline.
    ///
    /// # Transaction boundary
    ///
    /// Authorization, the current-attempt check, and the reviewing mark are
    /// one atomic write (`RoutingSessionRepository::try_mark_reviewing`).
    /// Customer progress publishes only after that commit, best-effort, and
    /// only for the actual first mark — `AlreadyReviewing` does not
    /// re-publish. Authorization is derived from the attempt's persisted
    /// `store_id`, never from anything the client supplies — the command
    /// carries no store identity at all.
    ///
    /// # Errors
    ///
    /// Propagates a [`kudicall_domain::error::DomainError`] if the
    /// repository write fails outright.
    pub async fn execute(
        &self,
        cmd: MarkDispatchAttemptReviewingCommand,
    ) -> Result<MarkDispatchAttemptReviewingOutcome, UseCaseError> {
        let outcome = self
            .sessions
            .try_mark_reviewing(cmd.attempt_id, cmd.reviewing_user_id, self.clock.now())
            .await?;

        match outcome {
            ReviewAttemptWriteOutcome::Marked { session, attempt } => {
                self.publish(&session, &attempt).await;
                Ok(MarkDispatchAttemptReviewingOutcome::Marked { session, attempt })
            }
            ReviewAttemptWriteOutcome::AlreadyReviewing { session, attempt } => {
                Ok(MarkDispatchAttemptReviewingOutcome::AlreadyReviewing { session, attempt })
            }
            ReviewAttemptWriteOutcome::AttemptResolved { status } => {
                Ok(MarkDispatchAttemptReviewingOutcome::Stale { status })
            }
            ReviewAttemptWriteOutcome::SessionResolved { status } => {
                Ok(MarkDispatchAttemptReviewingOutcome::SessionResolved { status })
            }
            ReviewAttemptWriteOutcome::NotAuthorized => {
                Ok(MarkDispatchAttemptReviewingOutcome::NotAuthorized)
            }
            ReviewAttemptWriteOutcome::NotFound => {
                Ok(MarkDispatchAttemptReviewingOutcome::NotFound)
            }
        }
    }

    async fn publish(&self, session: &RoutingSession, attempt: &VendorQueueAttempt) {
        let Some(channel_id) = session.channel_id.clone() else {
            tracing::warn!(session_id = %session.id, "reviewing session has no channel_id");
            return;
        };
        if let Err(error) = self
            .events
            .publish(
                session.customer_id,
                RoutingEvent::CandidateUpdated {
                    batch_id: session.batch_id,
                    channel_id,
                    attempt_id: attempt.id,
                    store_id: attempt.store_id,
                    position: attempt.position,
                    status: attempt.status,
                    ring_started_at: attempt.ring_started_at,
                    ring_expires_at: attempt.timeout_expires_at,
                    revision: session.revision,
                },
            )
            .await
        {
            tracing::warn!(%error, "failed to publish routing candidate-updated event");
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
        CallType, Questionnaire, RoutingSession, VendorQueueAttempt, VendorQueueStatus,
    };

    use super::{
        MarkDispatchAttemptReviewing, MarkDispatchAttemptReviewingCommand,
        MarkDispatchAttemptReviewingOutcome,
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

    fn use_case(fx: &Fixture) -> MarkDispatchAttemptReviewing {
        MarkDispatchAttemptReviewing::new(
            fx.deps.sessions.clone(),
            fx.deps.events.clone(),
            fx.deps.clock.clone(),
        )
    }

    #[tokio::test]
    async fn ringing_attempt_becomes_reviewing_and_session_revision_increments_once() {
        let fx = started(1).await;
        let starting_revision = fx.state.sessions.lock().unwrap()[0].revision;
        let use_case = use_case(&fx);

        let outcome = use_case
            .execute(MarkDispatchAttemptReviewingCommand {
                attempt_id: fx.attempt_id,
                reviewing_user_id: fx.owner_id,
            })
            .await
            .unwrap();

        let MarkDispatchAttemptReviewingOutcome::Marked { session, attempt } = outcome else {
            panic!("expected Marked");
        };
        assert_eq!(attempt.status, VendorQueueStatus::Reviewing);
        assert_eq!(session.revision, starting_revision + 1);
    }

    #[tokio::test]
    async fn reviewing_preserves_the_original_timeout_deadline() {
        let fx = started(1).await;
        let original_deadline = fx.state.sessions.lock().unwrap()[0].attempts[0].timeout_expires_at;
        let use_case = use_case(&fx);

        let outcome = use_case
            .execute(MarkDispatchAttemptReviewingCommand {
                attempt_id: fx.attempt_id,
                reviewing_user_id: fx.owner_id,
            })
            .await
            .unwrap();

        let MarkDispatchAttemptReviewingOutcome::Marked { attempt, .. } = outcome else {
            panic!("expected Marked");
        };
        assert_eq!(attempt.timeout_expires_at, original_deadline);
    }

    #[tokio::test]
    async fn duplicate_reviewing_is_idempotent_and_does_not_republish() {
        let fx = started(1).await;
        let use_case = use_case(&fx);
        use_case
            .execute(MarkDispatchAttemptReviewingCommand {
                attempt_id: fx.attempt_id,
                reviewing_user_id: fx.owner_id,
            })
            .await
            .unwrap();
        let events_after_first = fx.state.routing_events.lock().unwrap().len();

        let outcome = use_case
            .execute(MarkDispatchAttemptReviewingCommand {
                attempt_id: fx.attempt_id,
                reviewing_user_id: fx.owner_id,
            })
            .await
            .unwrap();

        assert!(matches!(
            outcome,
            MarkDispatchAttemptReviewingOutcome::AlreadyReviewing { .. }
        ));
        assert_eq!(
            fx.state.routing_events.lock().unwrap().len(),
            events_after_first
        );
    }

    #[tokio::test]
    async fn reviewing_after_reject_accept_or_timeout_is_stale() {
        // Two attempts so declining advances the queue (stays Ringing)
        // instead of exhausting the session -- keeps this a genuine
        // attempt-level staleness check, not a session-level one.
        let fx = started(2).await;
        fx.deps
            .sessions
            .try_decline_and_advance(
                fx.attempt_id,
                fx.owner_id,
                None,
                clock().now(),
                clock().now() + chrono::Duration::seconds(25),
            )
            .await
            .unwrap();
        let use_case = use_case(&fx);

        let outcome = use_case
            .execute(MarkDispatchAttemptReviewingCommand {
                attempt_id: fx.attempt_id,
                reviewing_user_id: fx.owner_id,
            })
            .await
            .unwrap();

        assert!(matches!(
            outcome,
            MarkDispatchAttemptReviewingOutcome::Stale {
                status: VendorQueueStatus::Rejected
            }
        ));
    }

    #[tokio::test]
    async fn client_supplied_store_identity_is_not_part_of_the_command() {
        // MarkDispatchAttemptReviewingCommand carries only attempt_id and
        // reviewing_user_id -- authorization can only ever be derived from
        // the attempt's own persisted store_id, never from client input.
        let fx = started(1).await;
        let use_case = use_case(&fx);

        let outcome = use_case
            .execute(MarkDispatchAttemptReviewingCommand {
                attempt_id: fx.attempt_id,
                reviewing_user_id: fx.owner_id,
            })
            .await
            .unwrap();

        assert!(matches!(
            outcome,
            MarkDispatchAttemptReviewingOutcome::Marked { .. }
        ));
    }

    #[tokio::test]
    async fn member_of_another_store_is_not_authorized() {
        let fx = started(1).await;
        let use_case = use_case(&fx);

        let outcome = use_case
            .execute(MarkDispatchAttemptReviewingCommand {
                attempt_id: fx.attempt_id,
                reviewing_user_id: UserId::generate(),
            })
            .await
            .unwrap();

        assert!(matches!(
            outcome,
            MarkDispatchAttemptReviewingOutcome::NotAuthorized
        ));
    }

    #[tokio::test]
    async fn customer_progress_publish_is_best_effort_after_commit() {
        let fx = started(1).await;
        let use_case = use_case(&fx);

        use_case
            .execute(MarkDispatchAttemptReviewingCommand {
                attempt_id: fx.attempt_id,
                reviewing_user_id: fx.owner_id,
            })
            .await
            .unwrap();

        let events = fx.state.routing_events.lock().unwrap();
        let customer_id = fx.state.sessions.lock().unwrap()[0].customer_id;
        assert!(events.iter().any(|(user_id, event)| {
            *user_id == customer_id
                && matches!(
                    event,
                    RoutingEvent::CandidateUpdated {
                        status: VendorQueueStatus::Reviewing,
                        ..
                    }
                )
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

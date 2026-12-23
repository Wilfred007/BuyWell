//! The [`RoutingEventPublisher`] port: best-effort delivery of routing
//! progress and outcome events. A dedicated port rather than reusing
//! `domain::realtime::RealtimePublisher`/`RealtimeEvent` — B1 is
//! concurrently adding its own call-events variants to that enum in a
//! separate worktree, and a routing-only port keeps this branch from
//! editing the same shared file. `infra` (sub-step C or D2) adapts this to
//! the real realtime/push pipe once both branches land. Mirrors
//! `crates/legacy/src/services/call/sequential_routing_service.rs:164-324,518-613`
//! without importing WebSocket maps, JSON, Actix, or notification clients
//! into `app`.

use chrono::{DateTime, Utc};
use kudicall_common::{StoreId, UserId, VendorQueueAttemptId};
use uuid::Uuid;

use crate::calls::value_object::{Questionnaire, TerminalReason, VendorQueueStatus};
use crate::calls::CallType;
use crate::error::DomainError;

/// One routing progress or outcome event, addressed to one user.
#[derive(Debug, Clone, PartialEq)]
pub enum RoutingEvent {
    /// A preview was activated and the first attempt started ringing.
    DispatchStarted {
        /// The client-facing batch id.
        batch_id: Uuid,
        /// The signaling channel.
        channel_id: String,
        /// How many candidates are queued.
        queue_size: u32,
        /// The session's revision at the time of this event.
        revision: u32,
    },
    /// One attempt's status changed. Poll-and-push: the client's REST
    /// fallback (`GetBatchState`) recovers this same information.
    CandidateUpdated {
        /// The client-facing batch id.
        batch_id: Uuid,
        /// The signaling channel.
        channel_id: String,
        /// Which attempt changed.
        attempt_id: VendorQueueAttemptId,
        /// The attempt's store.
        store_id: StoreId,
        /// The attempt's position in the queue.
        position: u32,
        /// The attempt's new status.
        status: VendorQueueStatus,
        /// When this attempt started ringing, if it did.
        ring_started_at: Option<DateTime<Utc>>,
        /// When this attempt's ring window expires, if currently ringing.
        ring_expires_at: Option<DateTime<Utc>>,
        /// The session's revision at the time of this event.
        revision: u32,
    },
    /// The currently-rung store's side of the call is ringing. Addressed to
    /// the store, not the customer — the customer side gets
    /// `CandidateUpdated`/`DispatchStarted`/`DispatchFailed`.
    IncomingRoutedCall {
        /// The client-facing batch id.
        batch_id: Uuid,
        /// The signaling channel.
        channel_id: String,
        /// The attempt now ringing.
        attempt_id: VendorQueueAttemptId,
        /// The store being rung.
        store_id: StoreId,
        /// Who is calling.
        caller_id: UserId,
        /// Audio or video.
        call_type: CallType,
        /// The confirmed pre-call questionnaire.
        questionnaire: Questionnaire,
    },
    /// One attempt was accepted and the session connected.
    DispatchAccepted {
        /// The client-facing batch id.
        batch_id: Uuid,
        /// The signaling channel.
        channel_id: String,
        /// The winning attempt.
        attempt_id: VendorQueueAttemptId,
        /// Who accepted.
        accepted_by: UserId,
        /// The session's revision at the time of this event.
        revision: u32,
    },
    /// The queue was exhausted without an acceptance, or the customer
    /// cancelled.
    DispatchFailed {
        /// The client-facing batch id.
        batch_id: Uuid,
        /// The signaling channel.
        channel_id: String,
        /// Why the session ended without connecting.
        reason: TerminalReason,
        /// How many candidates were tried before this outcome.
        tried_count: u32,
        /// The session's revision at the time of this event.
        revision: u32,
    },
}

/// Delivers [`RoutingEvent`]s to one user at a time.
#[async_trait::async_trait]
pub trait RoutingEventPublisher: Send + Sync {
    /// Publish `event`, addressed to `user_id`. Best-effort: callers log and
    /// continue on failure, exactly like `RealtimePublisher::publish` — see
    /// that port's own doc for the required `if let Err(e) = ... {
    /// tracing::warn!(...) }` call-site shape.
    async fn publish(&self, user_id: UserId, event: RoutingEvent) -> Result<(), DomainError>;
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use kudicall_common::UserId;

    use super::{RoutingEvent, RoutingEventPublisher};
    use crate::calls::value_object::TerminalReason;
    use crate::error::DomainError;

    struct RecordingPublisher {
        published: Mutex<Vec<(UserId, RoutingEvent)>>,
    }

    #[async_trait::async_trait]
    impl RoutingEventPublisher for RecordingPublisher {
        async fn publish(&self, user_id: UserId, event: RoutingEvent) -> Result<(), DomainError> {
            self.published.lock().unwrap().push((user_id, event));
            Ok(())
        }
    }

    #[tokio::test]
    async fn a_publisher_is_usable_as_a_trait_object() {
        let recorder = Arc::new(RecordingPublisher {
            published: Mutex::new(Vec::new()),
        });
        let publisher: Arc<dyn RoutingEventPublisher> = recorder.clone();
        let user_id = UserId::generate();
        let event = RoutingEvent::DispatchFailed {
            batch_id: uuid::Uuid::new_v4(),
            channel_id: "channel-1".to_string(),
            reason: TerminalReason::AllDeclined,
            tried_count: 3,
            revision: 2,
        };

        publisher
            .publish(user_id, event.clone())
            .await
            .expect("publish succeeds");

        assert_eq!(*recorder.published.lock().unwrap(), [(user_id, event)]);
    }

    #[test]
    fn every_routing_event_variant_is_exhaustively_matched() {
        // Compile-time drift guard: adding/removing a variant breaks this
        // match, forcing a conscious update here.
        fn describe(event: &RoutingEvent) -> &'static str {
            match event {
                RoutingEvent::DispatchStarted { .. } => "dispatch_started",
                RoutingEvent::CandidateUpdated { .. } => "candidate_updated",
                RoutingEvent::IncomingRoutedCall { .. } => "incoming_routed_call",
                RoutingEvent::DispatchAccepted { .. } => "dispatch_accepted",
                RoutingEvent::DispatchFailed { .. } => "dispatch_failed",
            }
        }

        assert_eq!(
            describe(&RoutingEvent::DispatchFailed {
                batch_id: uuid::Uuid::new_v4(),
                channel_id: "c".to_string(),
                reason: TerminalReason::Mixed,
                tried_count: 1,
                revision: 1,
            }),
            "dispatch_failed"
        );
    }
}

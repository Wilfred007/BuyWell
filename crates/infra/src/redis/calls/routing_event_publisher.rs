//! Redis-backed publication of call-routing progress events.

use std::sync::Arc;

use async_trait::async_trait;
use kudicall_common::UserId;
use kudicall_domain::calls::port::{RoutingEvent, RoutingEventPublisher};
use kudicall_domain::realtime::RealtimePublisher;
use kudicall_domain::DomainError;

use super::routing_wire::into_realtime_event;
use crate::redis::realtime::RedisRealtimeAdapter;

/// Publishes routing progress through the shared Phase 13 Redis realtime
/// adapter.
///
/// Sharing the adapter keeps routing events on the same per-user channel and
/// reuses its auto-reconnecting [`redis::aio::ConnectionManager`] rather than
/// opening a second publishing connection.
pub struct RedisRoutingEventPublisher {
    realtime: Arc<RedisRealtimeAdapter>,
}

impl RedisRoutingEventPublisher {
    /// Wrap the process's shared Redis realtime adapter.
    pub fn new(realtime: Arc<RedisRealtimeAdapter>) -> Self {
        Self { realtime }
    }
}

#[async_trait]
impl RoutingEventPublisher for RedisRoutingEventPublisher {
    async fn publish(&self, user_id: UserId, event: RoutingEvent) -> Result<(), DomainError> {
        RealtimePublisher::publish(self.realtime.as_ref(), user_id, into_realtime_event(event))
            .await
    }
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};
    use futures_util::StreamExt;
    use kudicall_common::{StoreId, UserId, VendorQueueAttemptId};
    use kudicall_domain::calls::port::{RoutingEvent, RoutingEventPublisher};
    use kudicall_domain::calls::{
        CallIntentType, CallType, FrequencyType, LocationType, Questionnaire, TerminalReason,
        UrgencyLevel, VendorQueueStatus,
    };
    use kudicall_domain::realtime::RealtimeEvent;
    use kudicall_domain::realtime::RealtimeSubscriber;
    use redis::AsyncCommands;

    use super::super::routing_wire::into_realtime_event;
    use super::RedisRoutingEventPublisher;
    use crate::redis::realtime::RedisRealtimeAdapter;

    fn routing_events() -> Vec<(RoutingEvent, RealtimeEvent, &'static str)> {
        let started_batch = uuid::Uuid::new_v4();
        let candidate_batch = uuid::Uuid::new_v4();
        let candidate_attempt = VendorQueueAttemptId::generate();
        let candidate_store = StoreId::generate();
        let ring_started_at = Utc
            .with_ymd_and_hms(2026, 8, 31, 10, 0, 0)
            .single()
            .expect("valid timestamp");
        let ring_expires_at = Utc
            .with_ymd_and_hms(2026, 8, 31, 10, 0, 30)
            .single()
            .expect("valid timestamp");
        let incoming_batch = uuid::Uuid::new_v4();
        let incoming_attempt = VendorQueueAttemptId::generate();
        let incoming_store = StoreId::generate();
        let caller_id = UserId::generate();
        let questionnaire = Questionnaire {
            intent_type: CallIntentType::ReadyToBuy,
            request_description: "A confirmed request with every questionnaire field".to_string(),
            urgency_level: UrgencyLevel::VeryUrgent,
            is_one_time: false,
            location_type: Some(LocationType::Office),
            frequency_type: FrequencyType::Occasionally,
            images: vec![
                "https://example.test/request-1.jpg".to_string(),
                "https://example.test/request-2.jpg".to_string(),
            ],
        };
        let accepted_batch = uuid::Uuid::new_v4();
        let accepted_attempt = VendorQueueAttemptId::generate();
        let accepted_by = UserId::generate();
        let failed_batch = uuid::Uuid::new_v4();

        vec![
            (
                RoutingEvent::DispatchStarted {
                    batch_id: started_batch,
                    channel_id: "routing-started".to_string(),
                    queue_size: 4,
                    revision: 3,
                },
                RealtimeEvent::DispatchStarted {
                    batch_id: started_batch,
                    channel_id: "routing-started".to_string(),
                    queue_size: 4,
                    revision: 3,
                },
                "DispatchStarted",
            ),
            (
                RoutingEvent::CandidateUpdated {
                    batch_id: candidate_batch,
                    channel_id: "routing-candidate".to_string(),
                    attempt_id: candidate_attempt,
                    store_id: candidate_store,
                    position: 2,
                    status: VendorQueueStatus::Reviewing,
                    ring_started_at: Some(ring_started_at),
                    ring_expires_at: Some(ring_expires_at),
                    revision: 7,
                },
                RealtimeEvent::CandidateUpdated {
                    batch_id: candidate_batch,
                    channel_id: "routing-candidate".to_string(),
                    attempt_id: candidate_attempt,
                    store_id: candidate_store,
                    position: 2,
                    status: VendorQueueStatus::Reviewing,
                    ring_started_at: Some(ring_started_at),
                    ring_expires_at: Some(ring_expires_at),
                    revision: 7,
                },
                "CandidateUpdated",
            ),
            (
                RoutingEvent::IncomingRoutedCall {
                    batch_id: incoming_batch,
                    channel_id: "routing-incoming".to_string(),
                    attempt_id: incoming_attempt,
                    store_id: incoming_store,
                    caller_id,
                    call_type: CallType::Video,
                    questionnaire: questionnaire.clone(),
                },
                RealtimeEvent::IncomingRoutedCall {
                    batch_id: incoming_batch,
                    channel_id: "routing-incoming".to_string(),
                    attempt_id: incoming_attempt,
                    store_id: incoming_store,
                    caller_id,
                    call_type: CallType::Video,
                    questionnaire,
                },
                "IncomingRoutedCall",
            ),
            (
                RoutingEvent::DispatchAccepted {
                    batch_id: accepted_batch,
                    channel_id: "routing-accepted".to_string(),
                    attempt_id: accepted_attempt,
                    accepted_by,
                    revision: 9,
                },
                RealtimeEvent::DispatchAccepted {
                    batch_id: accepted_batch,
                    channel_id: "routing-accepted".to_string(),
                    attempt_id: accepted_attempt,
                    accepted_by,
                    revision: 9,
                },
                "DispatchAccepted",
            ),
            (
                RoutingEvent::DispatchFailed {
                    batch_id: failed_batch,
                    channel_id: "routing-failed".to_string(),
                    reason: TerminalReason::Mixed,
                    tried_count: 5,
                    revision: 11,
                },
                RealtimeEvent::DispatchFailed {
                    batch_id: failed_batch,
                    channel_id: "routing-failed".to_string(),
                    reason: TerminalReason::Mixed,
                    tried_count: 5,
                    revision: 11,
                },
                "DispatchFailed",
            ),
        ]
    }

    #[test]
    fn every_routing_variant_maps_field_for_field() {
        for (routing, expected, _) in routing_events() {
            assert_eq!(into_realtime_event(routing), expected);
        }
    }

    fn redis_url() -> String {
        std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://localhost:6379".to_string())
    }

    #[tokio::test]
    async fn published_events_use_the_phase_13_user_wire_strictly() {
        let redis_url = redis_url();
        let shared_realtime = std::sync::Arc::new(
            RedisRealtimeAdapter::connect(&redis_url)
                .await
                .expect("REDIS_URL must point at a reachable Redis (see `make redis-up`)"),
        );
        let publisher = RedisRoutingEventPublisher::new(shared_realtime);
        let subscriber = RedisRealtimeAdapter::connect(&redis_url)
            .await
            .expect("REDIS_URL must point at a reachable Redis (see `make redis-up`)");
        let client = redis::Client::open(redis_url.as_str()).expect("REDIS_URL is valid");
        let intended_user = UserId::generate();
        let other_user = UserId::generate();
        let intended_channel = format!("user:{}", intended_user.as_uuid());
        let other_channel = format!("user:{}", other_user.as_uuid());
        let mut intended_raw = client
            .get_async_pubsub()
            .await
            .expect("raw intended-user subscription connects");
        intended_raw
            .subscribe(&intended_channel)
            .await
            .expect("intended-user subscription succeeds");
        let mut other_raw = client
            .get_async_pubsub()
            .await
            .expect("raw other-user subscription connects");
        other_raw
            .subscribe(&other_channel)
            .await
            .expect("other-user subscription succeeds");

        tokio::time::sleep(std::time::Duration::from_millis(200)).await;

        for (routing, expected, stable_type) in routing_events() {
            publisher
                .publish(intended_user, routing)
                .await
                .expect("routing publish succeeds");

            let raw_message = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                intended_raw.on_message().next(),
            )
            .await
            .expect("intended user's raw event arrives within the timeout")
            .expect("intended user's raw event stream remains open");
            let payload: String = raw_message.get_payload().expect("payload is a string");
            let json: serde_json::Value = serde_json::from_str(&payload).expect("payload is JSON");
            assert_eq!(json["type"], stable_type);

            let (received_user, received_event) = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                RealtimeSubscriber::recv(&subscriber),
            )
            .await
            .expect("Phase 13 subscriber receives the event within the timeout")
            .expect("Phase 13 subscriber decodes the event");
            assert_eq!(received_user, intended_user);
            assert_eq!(received_event, expected);
        }

        assert!(
            tokio::time::timeout(
                std::time::Duration::from_millis(500),
                other_raw.on_message().next(),
            )
            .await
            .is_err(),
            "events addressed to one user must not reach another user's channel"
        );

        let mut raw_publisher = client
            .get_connection_manager()
            .await
            .expect("raw publisher connects");
        let unknown_status = serde_json::json!({
            "type": "CandidateUpdated",
            "batch_id": uuid::Uuid::new_v4(),
            "channel_id": "invalid-routing-status",
            "attempt_id": VendorQueueAttemptId::generate(),
            "store_id": StoreId::generate(),
            "position": 1,
            "status": "RINGING_BY_TELEPATHY",
            "ring_started_at": null,
            "ring_expires_at": null,
            "revision": 1,
        })
        .to_string();
        let _: () = raw_publisher
            .publish(&intended_channel, unknown_status)
            .await
            .expect("invalid-status fixture publishes");
        assert!(
            RealtimeSubscriber::recv(&subscriber).await.is_err(),
            "unknown routing status labels must fail decoding"
        );

        let unknown_type = serde_json::json!({
            "type": "RoutingByTelepathy",
            "channel_id": "invalid-routing-type",
        })
        .to_string();
        let _: () = raw_publisher
            .publish(&intended_channel, unknown_type)
            .await
            .expect("invalid-type fixture publishes");
        assert!(
            RealtimeSubscriber::recv(&subscriber).await.is_err(),
            "unknown routing event type labels must fail decoding"
        );
    }
}

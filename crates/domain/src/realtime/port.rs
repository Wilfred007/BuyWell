//! The [`RealtimePublisher`] and [`RealtimeSubscriber`] ports: the interface
//! `app` depends on to emit realtime events, and the interface `api`'s
//! fanout listener depends on to receive them. `infra` implements both on one
//! adapter (the Redis pub/sub bridge — see the spec §3.2).

use async_trait::async_trait;
use kudicall_common::UserId;

use crate::realtime::event::RealtimeEvent;
use crate::DomainError;

/// Emit a realtime event to a user. `app`'s use cases depend on
/// `Arc<dyn RealtimePublisher>`, called once after their transaction commits
/// — never inside it (see the spec §3.3: this is best-effort delivery, not a
/// money-safety guarantee, so it must never be allowed to fail a use case).
///
/// # Errors
///
/// [`DomainError::Storage`] if the underlying adapter cannot reach its
/// transport. Callers should log and continue, not propagate — see
/// `RealtimePublisher::publish`'s call sites in sub-step B for the exact
/// `if let Err(e) = ... { tracing::warn!(...) }` pattern this requires.
#[async_trait]
pub trait RealtimePublisher: Send + Sync {
    /// Publish `event`, addressed to `user_id`.
    async fn publish(&self, user_id: UserId, event: RealtimeEvent) -> Result<(), DomainError>;
}

/// Receive realtime events published on any replica. `api`'s fanout listener
/// depends on `Arc<dyn RealtimeSubscriber>`, calling `recv` in a loop and
/// pushing each event into its local per-replica registry.
///
/// # Errors
///
/// [`DomainError::Storage`] if the underlying subscription breaks. The
/// listener's reconnect policy lives in `infra` (see the spec §3.1 — the
/// subscribe side is not wrapped by `redis`'s connection manager, so the
/// adapter reconnects manually); `recv` returning an error means one attempt
/// failed, not that the subscription is permanently dead.
#[async_trait]
pub trait RealtimeSubscriber: Send + Sync {
    /// Block until the next event arrives, from any user's channel.
    async fn recv(&self) -> Result<(UserId, RealtimeEvent), DomainError>;
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;
    use kudicall_common::{CartId, UserId};

    use super::{RealtimePublisher, RealtimeSubscriber};
    use crate::realtime::event::RealtimeEvent;
    use crate::DomainError;

    struct RecordingPublisher {
        published: Mutex<Vec<(UserId, RealtimeEvent)>>,
    }

    #[async_trait]
    impl RealtimePublisher for RecordingPublisher {
        async fn publish(&self, user_id: UserId, event: RealtimeEvent) -> Result<(), DomainError> {
            self.published
                .lock()
                .expect("lock poisoned")
                .push((user_id, event));
            Ok(())
        }
    }

    #[tokio::test]
    async fn a_publisher_is_usable_as_a_trait_object() {
        let publisher: Arc<dyn RealtimePublisher> = Arc::new(RecordingPublisher {
            published: Mutex::new(Vec::new()),
        });
        let user_id = UserId::generate();
        let cart_id = CartId::generate();

        publisher
            .publish(user_id, RealtimeEvent::CartUpdated { cart_id })
            .await
            .expect("publish succeeds");
    }

    struct FixedSubscriber {
        next: Mutex<Option<(UserId, RealtimeEvent)>>,
    }

    #[async_trait]
    impl RealtimeSubscriber for FixedSubscriber {
        async fn recv(&self) -> Result<(UserId, RealtimeEvent), DomainError> {
            self.next
                .lock()
                .expect("lock poisoned")
                .take()
                .ok_or_else(|| DomainError::Storage("no more events".to_string()))
        }
    }

    #[tokio::test]
    async fn a_subscriber_is_usable_as_a_trait_object() {
        let user_id = UserId::generate();
        let cart_id = CartId::generate();
        let subscriber: Arc<dyn RealtimeSubscriber> = Arc::new(FixedSubscriber {
            next: Mutex::new(Some((user_id, RealtimeEvent::CartUpdated { cart_id }))),
        });

        let (got_user, got_event) = subscriber.recv().await.expect("recv succeeds");
        assert_eq!(got_user, user_id);
        assert_eq!(got_event, RealtimeEvent::CartUpdated { cart_id });
    }

    #[tokio::test]
    async fn a_subscriber_error_is_a_storage_domain_error() {
        let subscriber: Arc<dyn RealtimeSubscriber> = Arc::new(FixedSubscriber {
            next: Mutex::new(None),
        });

        let err = subscriber.recv().await.expect_err("no event queued");
        assert!(matches!(err, DomainError::Storage(_)));
    }
}

//! [`spawn_fanout_listener`]: the loop that takes events off a
//! [`RealtimeSubscriber`] (published by any replica, for any user) and
//! pushes each one into this replica's local [`Registry`] — the bridge
//! between cross-replica delivery (Redis) and this process's own live
//! connections.

use std::sync::Arc;

use kudicall_domain::realtime::RealtimeSubscriber;

use crate::ws::message::WsOutgoingMessage;
use crate::ws::registry::Registry;

/// Spawn the fanout loop onto the actix runtime. Detached, not joined —
/// like every other background loop in `server::http::run`, its job is to
/// keep running for as long as the process serves HTTP, not to be waited
/// on.
///
/// A `recv` error is logged and the loop retries immediately rather than
/// exiting: the adapter's own reconnect logic (see
/// `infra::redis::realtime::RedisRealtimeAdapter`) is what actually
/// recovers a dropped Redis connection, so this loop only needs to not give
/// up because one attempt failed.
pub fn spawn_fanout_listener(subscriber: Arc<dyn RealtimeSubscriber>, registry: Arc<Registry>) {
    actix_web::rt::spawn(async move {
        loop {
            match subscriber.recv().await {
                Ok((user_id, event)) => {
                    registry
                        .send_to(user_id, &WsOutgoingMessage::from(event))
                        .await;
                }
                Err(error) => {
                    tracing::warn!(
                        %error,
                        "realtime fanout listener failed to receive an event"
                    );
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use kudicall_common::{CartId, UserId};
    use kudicall_domain::realtime::RealtimeEvent;
    use kudicall_domain::DomainError;
    use std::time::Duration;
    use tokio::sync::Notify;

    /// Answers a fixed sequence of `recv` outcomes, then blocks forever —
    /// a real subscriber never terminates, and the fanout loop must not
    /// either.
    struct ScriptedSubscriber {
        outcomes: std::sync::Mutex<Vec<Result<(UserId, RealtimeEvent), DomainError>>>,
        drained: Arc<Notify>,
    }

    #[async_trait]
    impl RealtimeSubscriber for ScriptedSubscriber {
        async fn recv(&self) -> Result<(UserId, RealtimeEvent), DomainError> {
            let next = self.outcomes.lock().expect("lock poisoned").pop();
            match next {
                Some(outcome) => outcome,
                None => {
                    self.drained.notify_one();
                    std::future::pending().await
                }
            }
        }
    }

    // `actix_web::test`, not `tokio::test`: `spawn_fanout_listener` calls
    // `actix_web::rt::spawn`, which needs an actix `System` running, not a
    // bare Tokio runtime.
    #[actix_web::test]
    async fn a_receive_error_is_logged_and_the_loop_keeps_going() {
        let drained = Arc::new(Notify::new());
        let user_id = UserId::generate();
        let event = RealtimeEvent::CartUpdated {
            cart_id: CartId::generate(),
        };

        // `pop()` drains this back-to-front, so list the error first to
        // have it *received* first.
        let subscriber: Arc<dyn RealtimeSubscriber> = Arc::new(ScriptedSubscriber {
            outcomes: std::sync::Mutex::new(vec![
                Ok((user_id, event)),
                Err(DomainError::Storage("simulated redis blip".to_string())),
            ]),
            drained: drained.clone(),
        });
        let registry = Arc::new(Registry::default());

        spawn_fanout_listener(subscriber, registry);

        tokio::time::timeout(Duration::from_secs(2), drained.notified())
            .await
            .expect("the loop drains both scripted outcomes and keeps polling, not panicking");
    }
}

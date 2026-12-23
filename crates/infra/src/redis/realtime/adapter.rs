//! [`RedisRealtimeAdapter`]: the real, network-backed implementation of both
//! `RealtimePublisher` and `RealtimeSubscriber`, replacing
//! `NoopRealtimePublisher` at sub-step D. One Redis channel per user
//! (`user:{id}`) carries every replica's realtime events to every other
//! replica — see
//! `artifacts/specs/2026-08-17-phase13-websocket-rewrite.md` §3.1-3.2.

use async_trait::async_trait;
use futures_util::StreamExt;
use kudicall_common::UserId;
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher, RealtimeSubscriber};
use kudicall_domain::DomainError;
use redis::aio::{ConnectionManager, PubSub};
use redis::AsyncCommands;
use tokio::sync::Mutex;

use super::wire::{decode_event, encode_event};

/// Every user's channel is `user:{id}`; the subscriber pattern-matches all
/// of them with one `PSUBSCRIBE`.
const CHANNEL_PREFIX: &str = "user:";
const CHANNEL_PATTERN: &str = "user:*";

fn channel_for(user_id: UserId) -> String {
    format!("{CHANNEL_PREFIX}{}", user_id.as_uuid())
}

fn user_from_channel(channel: &str) -> Result<UserId, DomainError> {
    let raw = channel.strip_prefix(CHANNEL_PREFIX).ok_or_else(|| {
        DomainError::Storage(format!(
            "realtime pub/sub message arrived on an unexpected channel: {channel}"
        ))
    })?;
    raw.parse::<uuid::Uuid>()
        .map(UserId::from_uuid)
        .map_err(|error| {
            DomainError::Storage(format!(
                "realtime pub/sub channel `{channel}` does not name a user id: {error}"
            ))
        })
}

/// Publishes and subscribes over one pair of Redis connections: a
/// [`ConnectionManager`] (auto-reconnecting) for `PUBLISH`, and a [`PubSub`]
/// connection — which redis-rs does not wrap in the connection manager —
/// for `PSUBSCRIBE`, reconnected by hand whenever its message stream ends.
pub struct RedisRealtimeAdapter {
    client: redis::Client,
    publisher: ConnectionManager,
    subscriber: Mutex<PubSub>,
}

impl RedisRealtimeAdapter {
    /// Connect to `redis_url`, opening both the publish and the subscribe
    /// side, and subscribe once to every user's channel.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`] if `redis_url` is invalid, either connection
    /// cannot be established, or the initial `PSUBSCRIBE` fails.
    pub async fn connect(redis_url: &str) -> Result<Self, DomainError> {
        let client = redis::Client::open(redis_url)
            .map_err(|error| DomainError::Storage(format!("invalid REDIS_URL: {error}")))?;
        let publisher = client.get_connection_manager().await.map_err(|error| {
            DomainError::Storage(format!(
                "could not open the realtime publish connection: {error}"
            ))
        })?;
        let subscriber = Self::open_subscription(&client).await?;
        Ok(Self {
            client,
            publisher,
            subscriber: Mutex::new(subscriber),
        })
    }

    async fn open_subscription(client: &redis::Client) -> Result<PubSub, DomainError> {
        let mut pubsub = client.get_async_pubsub().await.map_err(|error| {
            DomainError::Storage(format!(
                "could not open the realtime subscribe connection: {error}"
            ))
        })?;
        pubsub.psubscribe(CHANNEL_PATTERN).await.map_err(|error| {
            DomainError::Storage(format!(
                "could not subscribe to `{CHANNEL_PATTERN}`: {error}"
            ))
        })?;
        Ok(pubsub)
    }
}

#[async_trait]
impl RealtimePublisher for RedisRealtimeAdapter {
    async fn publish(&self, user_id: UserId, event: RealtimeEvent) -> Result<(), DomainError> {
        let payload = encode_event(&event)?;
        // `ConnectionManager` is designed to be cloned for concurrent use —
        // the clone shares the same underlying connection, it does not open
        // a new one.
        let mut connection = self.publisher.clone();
        let _: () = connection
            .publish(channel_for(user_id), payload)
            .await
            .map_err(|error| DomainError::Storage(format!("realtime publish failed: {error}")))?;
        Ok(())
    }
}

#[async_trait]
impl RealtimeSubscriber for RedisRealtimeAdapter {
    async fn recv(&self) -> Result<(UserId, RealtimeEvent), DomainError> {
        let mut guard = self.subscriber.lock().await;
        loop {
            let next = {
                let mut stream = guard.on_message();
                stream.next().await
            };
            let Some(msg) = next else {
                // The connection dropped; the pub/sub subscription state
                // lives on the connection itself, not the borrowed stream,
                // so a fresh `PSUBSCRIBE` on a new connection is the only
                // way back in — matching the "subscriber reconnects
                // manually on stream-end" posture the domain port documents.
                tracing::warn!("realtime pub/sub stream ended; reconnecting");
                *guard = Self::open_subscription(&self.client).await?;
                continue;
            };
            let user_id = user_from_channel(msg.get_channel_name())?;
            let payload: String = msg.get_payload().map_err(|error| {
                DomainError::Storage(format!(
                    "realtime pub/sub payload was not a string: {error}"
                ))
            })?;
            return Ok((user_id, decode_event(&payload)?));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kudicall_common::CartId;

    fn redis_url() -> String {
        std::env::var("REDIS_URL").unwrap_or_else(|_| "redis://localhost:6379".to_string())
    }

    /// A test that cannot reach its dependency must fail, never skip
    /// (CLAUDE.md §10) — `connect` itself is the failure point if no Redis
    /// is reachable, so there is nothing to special-case.
    async fn adapter() -> RedisRealtimeAdapter {
        RedisRealtimeAdapter::connect(&redis_url())
            .await
            .expect("REDIS_URL must point at a reachable Redis (see `make redis-up`)")
    }

    /// `PSUBSCRIBE "user:*"` is global to the Redis server, not scoped per
    /// test — other tests in this same file run concurrently against the
    /// same container and publish their own events on the same pattern.
    /// A real fanout listener already has to tolerate an interleaved stream
    /// of many users' events and route by user id rather than assume the
    /// very next message is its own; this loop does the same, bounded by an
    /// overall timeout so a genuinely missing event still fails the test.
    async fn recv_for(subscriber: &RedisRealtimeAdapter, expected_user: UserId) -> RealtimeEvent {
        tokio::time::timeout(std::time::Duration::from_secs(5), async {
            loop {
                let (user_id, event) = RealtimeSubscriber::recv(subscriber)
                    .await
                    .expect("recv succeeds");
                if user_id == expected_user {
                    return event;
                }
            }
        })
        .await
        .expect("the expected user's event arrives within the timeout")
    }

    #[tokio::test]
    async fn a_published_event_is_received_on_the_right_users_channel() {
        let publisher = adapter().await;
        let subscriber = adapter().await;
        let user_id = UserId::generate();
        let event = RealtimeEvent::CartUpdated {
            cart_id: CartId::generate(),
        };

        // The subscriber's own `PSUBSCRIBE` needs a moment to register with
        // the server before a publish sent concurrently is guaranteed to
        // reach it — Redis pub/sub delivers only to subscribers already
        // registered when `PUBLISH` runs.
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;

        RealtimePublisher::publish(&publisher, user_id, event.clone())
            .await
            .expect("publish succeeds");

        let received_event = recv_for(&subscriber, user_id).await;
        assert_eq!(received_event, event);
    }

    #[tokio::test]
    async fn an_event_for_one_user_is_not_delivered_as_another_users() {
        let publisher = adapter().await;
        let subscriber = adapter().await;
        let (addressed_to, someone_else) = (UserId::generate(), UserId::generate());

        tokio::time::sleep(std::time::Duration::from_millis(200)).await;

        RealtimePublisher::publish(
            &publisher,
            addressed_to,
            RealtimeEvent::CartUpdated {
                cart_id: CartId::generate(),
            },
        )
        .await
        .expect("publish succeeds");

        // `recv_for` already proves delivery is routed by the *addressed*
        // user; this asserts the negative directly — a bounded wait for
        // `someone_else`'s channel must find nothing, not this event
        // misrouted onto it.
        let raced = tokio::time::timeout(
            std::time::Duration::from_millis(500),
            recv_for(&subscriber, someone_else),
        )
        .await;
        assert!(
            raced.is_err(),
            "an event addressed to one user must never be delivered as another's"
        );
    }
}

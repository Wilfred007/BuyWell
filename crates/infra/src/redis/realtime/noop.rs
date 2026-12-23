//! A no-op [`RealtimePublisher`]: discards every event, always succeeds.
//!
//! Temporary. Wired into `server`'s composition root
//! (`crates/server/src/wiring/mod.rs`'s `build_commerce`/`build_wallet`/
//! `build_messaging`) so the cart, wallet, and messaging use cases — which
//! require a concrete `Arc<dyn RealtimePublisher>` — compile and run today.
//! The real Redis-backed adapter ([`super::RedisRealtimeAdapter`]) now
//! exists (sub-step C); sub-step D is what replaces these construction
//! sites with it, the same point those functions' signatures change anyway
//! to thread `REDIS_URL`-backed wiring through. See
//! `artifacts/specs/2026-08-17-phase13-websocket-rewrite.md` §3.2's "Sub-step B
//! split" note and §3.4's `NoopRealtimePublisher` paragraph.

use async_trait::async_trait;
use kudicall_common::UserId;
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::DomainError;

/// Discards every event. See the module doc for why this exists.
pub struct NoopRealtimePublisher;

#[async_trait]
impl RealtimePublisher for NoopRealtimePublisher {
    async fn publish(&self, user_id: UserId, event: RealtimeEvent) -> Result<(), DomainError> {
        tracing::debug!(
            ?user_id,
            ?event,
            "realtime event discarded: no publisher wired yet"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use kudicall_common::{CartId, UserId};
    use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};

    use super::NoopRealtimePublisher;

    #[tokio::test]
    async fn it_always_succeeds_and_discards_the_event() {
        let publisher = NoopRealtimePublisher;
        let result = publisher
            .publish(
                UserId::generate(),
                RealtimeEvent::CartUpdated {
                    cart_id: CartId::generate(),
                },
            )
            .await;
        assert!(result.is_ok());
    }
}

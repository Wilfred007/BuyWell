//! The [`BulkDispatchSignalRegistry`] port: delivers a live accept/decline/
//! reviewing/hang-up signal to whichever `RunBulkDispatch` invocation is
//! registered for a given `channel_id`. Mirrors legacy's
//! `BulkDispatchSignalMap` (an in-process `DashMap<String,
//! mpsc::UnboundedSender<BulkSignal>>>`) — see this plan's "Design
//! decisions" §2 for why this is a real, separate port rather than folded
//! into `CallRepository`.

use std::time::Duration;

use kudicall_common::UserId;

use crate::error::DomainError;

/// A live signal for an in-flight bulk dispatch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BulkDispatchSignal {
    /// The currently-rung candidate's team member accepted.
    Accepted {
        /// Which team member accepted.
        vendor_user_id: UserId,
    },
    /// The currently-rung candidate declined.
    Declined,
    /// The currently-rung candidate opened the incoming-call screen but has
    /// not yet responded. Does **not** settle the attempt — `RunBulkDispatch`
    /// keeps waiting after receiving this, mirroring
    /// `bulk_dispatch.rs:778-802`'s `continue`.
    Reviewing,
    /// The caller hung up before any candidate accepted.
    CallerHungUp,
}

/// Delivers signals to, and waits on signals for, an in-flight bulk
/// dispatch identified by `channel_id`.
#[async_trait::async_trait]
pub trait BulkDispatchSignalRegistry: Send + Sync {
    /// Register `channel_id` before the dispatch loop starts ringing
    /// candidates, mirroring the legacy `mpsc` channel setup in
    /// `crates/legacy/src/handlers/ws_message_handlers/start_call_handler.rs:2022-2024`.
    /// Once registered, signals queue for later `wait` calls even when the
    /// loop is busy delivering the current ring and is not polling yet.
    async fn register(&self, channel_id: &str) -> Result<(), DomainError>;

    /// Remove any queued signals for `channel_id` once the dispatch loop is
    /// finished, matching the legacy cleanup paths in
    /// `crates/legacy/src/services/call/bulk_dispatch.rs:713-717` and
    /// `crates/legacy/src/services/call/bulk_dispatch.rs:834-840`.
    /// This operation is synchronous so a dispatch registration can clean
    /// itself up from [`Drop`] when its future is cancelled mid-await.
    fn unregister(&self, channel_id: &str) -> Result<(), DomainError>;

    /// Deliver `signal` to the registered dispatch for `channel_id`.
    /// Signals queue until `wait` consumes them; this is a no-op, not an
    /// error, only when `channel_id` is not registered, matching legacy's
    /// silent `bulk_signals.get(&channel_id)` miss in
    /// `crates/legacy/src/handlers/call_control_handler.rs:382-387`.
    async fn signal(&self, channel_id: &str, signal: BulkDispatchSignal)
        -> Result<(), DomainError>;

    /// Block until a signal arrives for `channel_id` or `timeout` elapses.
    /// `Ok(None)` on timeout, matching `tokio::select!`'s two-armed race in
    /// `crates/legacy/src/services/call/bulk_dispatch.rs:759-811`. Called
    /// only by `RunBulkDispatch`'s own loop, once per candidate, after the
    /// channel has already been registered.
    async fn wait(
        &self,
        channel_id: &str,
        timeout: Duration,
    ) -> Result<Option<BulkDispatchSignal>, DomainError>;
}

#[cfg(test)]
mod tests {
    use std::collections::{HashMap, VecDeque};
    use std::sync::Mutex;

    use super::*;

    #[derive(Default)]
    struct ContractRegistry {
        queues: Mutex<HashMap<String, VecDeque<BulkDispatchSignal>>>,
    }

    #[async_trait::async_trait]
    impl BulkDispatchSignalRegistry for ContractRegistry {
        async fn register(&self, channel_id: &str) -> Result<(), DomainError> {
            self.queues
                .lock()
                .expect("contract registry mutex poisoned")
                .entry(channel_id.to_string())
                .or_default();
            Ok(())
        }

        fn unregister(&self, channel_id: &str) -> Result<(), DomainError> {
            self.queues
                .lock()
                .expect("contract registry mutex poisoned")
                .remove(channel_id);
            Ok(())
        }

        async fn signal(
            &self,
            channel_id: &str,
            signal: BulkDispatchSignal,
        ) -> Result<(), DomainError> {
            if let Some(queue) = self
                .queues
                .lock()
                .expect("contract registry mutex poisoned")
                .get_mut(channel_id)
            {
                queue.push_back(signal);
            }
            Ok(())
        }

        async fn wait(
            &self,
            channel_id: &str,
            _timeout: Duration,
        ) -> Result<Option<BulkDispatchSignal>, DomainError> {
            Ok(self
                .queues
                .lock()
                .expect("contract registry mutex poisoned")
                .get_mut(channel_id)
                .and_then(VecDeque::pop_front))
        }
    }

    #[tokio::test]
    async fn registered_channels_buffer_signals_before_wait_polls() {
        let registry = ContractRegistry::default();
        registry.register("channel-1").await.unwrap();

        registry
            .signal("channel-1", BulkDispatchSignal::Declined)
            .await
            .unwrap();

        assert_eq!(
            registry
                .wait("channel-1", Duration::from_millis(1))
                .await
                .unwrap(),
            Some(BulkDispatchSignal::Declined)
        );
    }

    #[tokio::test]
    async fn unregistering_drops_buffered_signals_and_future_signals_noop() {
        let registry = ContractRegistry::default();
        registry.register("channel-1").await.unwrap();
        registry
            .signal("channel-1", BulkDispatchSignal::CallerHungUp)
            .await
            .unwrap();

        registry.unregister("channel-1").unwrap();
        registry
            .signal("channel-1", BulkDispatchSignal::Declined)
            .await
            .unwrap();

        registry.register("channel-1").await.unwrap();

        assert_eq!(
            registry
                .wait("channel-1", Duration::from_millis(1))
                .await
                .unwrap(),
            None
        );
    }
}

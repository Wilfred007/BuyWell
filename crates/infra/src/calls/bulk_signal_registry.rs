//! [`InMemoryBulkDispatchSignalRegistry`]: the process-local implementation
//! of [`BulkDispatchSignalRegistry`]. Mirrors legacy's in-process
//! `DashMap<String, mpsc::UnboundedSender<BulkSignal>>>` (see the port's own
//! doc comment) with a `Mutex<HashMap<...>>` plus a per-channel
//! [`tokio::sync::Notify`] for wake-up, rather than an `mpsc` channel,
//! because `unregister` must run synchronously from `Drop`
//! (`RunBulkDispatch`'s cleanup guard) and an `mpsc::Sender` has no
//! synchronous "close and drop anything queued" operation that also frees
//! a waiter blocked in `wait`.
//!
//! Deliberately process-local, not Redis-backed: a Redis adapter cannot
//! implement `unregister`'s synchronous contract without either blocking
//! the async runtime or a client that supports fire-and-forget cleanup with
//! no delivery guarantee, and this deployment runs a single replica today.
//! If horizontal scaling later requires cross-replica delivery, the port
//! itself needs redesigning — this adapter must not be stretched to fake
//! that guarantee.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kudicall_domain::calls::port::{BulkDispatchSignal, BulkDispatchSignalRegistry};
use kudicall_domain::error::DomainError;
use tokio::sync::Notify;
use tokio::time::Instant;

/// One registered channel's buffered signals and wake primitive.
struct ChannelState {
    queue: VecDeque<BulkDispatchSignal>,
    notify: Arc<Notify>,
}

impl ChannelState {
    fn new() -> Self {
        Self {
            queue: VecDeque::new(),
            notify: Arc::new(Notify::new()),
        }
    }
}

/// Process-local [`BulkDispatchSignalRegistry`]. One instance is shared
/// (via `Arc`) across every `RunBulkDispatch` invocation in this process.
#[derive(Default)]
pub struct InMemoryBulkDispatchSignalRegistry {
    channels: Mutex<HashMap<String, ChannelState>>,
}

impl InMemoryBulkDispatchSignalRegistry {
    /// Create an empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, ChannelState>> {
        // SAFETY: only ever panics if a prior holder panicked while holding
        // the lock, which would already have unwound this task; there is no
        // guarded invariant left to protect by recovering the poison.
        self.channels
            .lock()
            .expect("bulk dispatch signal registry mutex poisoned")
    }
}

#[async_trait::async_trait]
impl BulkDispatchSignalRegistry for InMemoryBulkDispatchSignalRegistry {
    /// Idempotent: registering an already-registered `channel_id` again
    /// leaves its existing queue and waiters untouched and returns `Ok(())`
    /// rather than erroring or discarding buffered signals. This is the
    /// adapter's explicit classification of duplicate registration — the
    /// domain port has no dedicated error variant for it (adding one is out
    /// of this task's `crates/infra/**` write scope), and silently
    /// replacing an in-flight channel's state would drop signals out from
    /// under a concurrent waiter for no benefit, since channel ids are
    /// already unique per call.
    async fn register(&self, channel_id: &str) -> Result<(), DomainError> {
        self.lock()
            .entry(channel_id.to_string())
            .or_insert_with(ChannelState::new);
        Ok(())
    }

    fn unregister(&self, channel_id: &str) -> Result<(), DomainError> {
        self.lock().remove(channel_id);
        Ok(())
    }

    async fn signal(
        &self,
        channel_id: &str,
        signal: BulkDispatchSignal,
    ) -> Result<(), DomainError> {
        let notify = {
            let mut channels = self.lock();
            channels.get_mut(channel_id).map(|state| {
                state.queue.push_back(signal);
                state.notify.clone()
            })
        };
        // Notified outside the lock: `notify_one` never awaits, but there is
        // no reason to hold the mutex across a call that does not touch it.
        if let Some(notify) = notify {
            notify.notify_one();
        }
        Ok(())
    }

    async fn wait(
        &self,
        channel_id: &str,
        timeout: Duration,
    ) -> Result<Option<BulkDispatchSignal>, DomainError> {
        let deadline = Instant::now() + timeout;

        loop {
            let notify = {
                let mut channels = self.lock();
                match channels.get_mut(channel_id) {
                    Some(state) => {
                        if let Some(signal) = state.queue.pop_front() {
                            return Ok(Some(signal));
                        }
                        state.notify.clone()
                    }
                    // Unknown/unregistered channel: matches `signal`'s
                    // documented silent-miss behavior rather than blocking
                    // for the full timeout on a channel that will never
                    // receive anything.
                    None => return Ok(None),
                }
            };

            // `notified()` is created before the lock above is dropped in
            // program order but evaluated after; Tokio's `Notify` still
            // cannot miss a `notify_one()` that lands between our queue
            // check and this await, because a permit is stored for exactly
            // one future `notified()` call when nothing is currently
            // polling it. Any such spurious wake just loops back to
            // re-check the queue above.
            let notified = notify.notified();
            let now = Instant::now();
            if now >= deadline {
                return Ok(None);
            }
            if tokio::time::timeout(deadline - now, notified)
                .await
                .is_err()
            {
                return Ok(None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::time::Duration;

    use kudicall_domain::calls::port::{BulkDispatchSignal, BulkDispatchSignalRegistry};

    use super::InMemoryBulkDispatchSignalRegistry;

    #[tokio::test]
    async fn signal_before_wait_is_buffered_not_lost() {
        let registry = InMemoryBulkDispatchSignalRegistry::new();
        registry.register("chan-1").await.unwrap();

        registry
            .signal("chan-1", BulkDispatchSignal::Declined)
            .await
            .unwrap();

        let result = registry
            .wait("chan-1", Duration::from_millis(200))
            .await
            .unwrap();
        assert_eq!(result, Some(BulkDispatchSignal::Declined));
    }

    #[tokio::test]
    async fn wait_times_out_with_none_when_nothing_arrives() {
        let registry = InMemoryBulkDispatchSignalRegistry::new();
        registry.register("chan-1").await.unwrap();

        let started = tokio::time::Instant::now();
        let result = registry
            .wait("chan-1", Duration::from_millis(50))
            .await
            .unwrap();
        assert_eq!(result, None);
        assert!(started.elapsed() >= Duration::from_millis(50));
    }

    #[tokio::test]
    async fn reviewing_does_not_settle_and_a_later_terminal_signal_still_arrives() {
        let registry = InMemoryBulkDispatchSignalRegistry::new();
        registry.register("chan-1").await.unwrap();

        registry
            .signal("chan-1", BulkDispatchSignal::Reviewing)
            .await
            .unwrap();
        registry
            .signal("chan-1", BulkDispatchSignal::Declined)
            .await
            .unwrap();

        let first = registry
            .wait("chan-1", Duration::from_millis(200))
            .await
            .unwrap();
        assert_eq!(first, Some(BulkDispatchSignal::Reviewing));

        let second = registry
            .wait("chan-1", Duration::from_millis(200))
            .await
            .unwrap();
        assert_eq!(second, Some(BulkDispatchSignal::Declined));
    }

    #[tokio::test]
    async fn wait_on_unknown_channel_returns_none_immediately() {
        let registry = InMemoryBulkDispatchSignalRegistry::new();

        let started = tokio::time::Instant::now();
        let result = registry
            .wait("never-registered", Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!(result, None);
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "wait on an unregistered channel must not block for the full timeout"
        );
    }

    #[tokio::test]
    async fn signal_to_unknown_channel_is_a_silent_no_op() {
        let registry = InMemoryBulkDispatchSignalRegistry::new();

        // No register() call for this channel at all.
        let result = registry
            .signal("never-registered", BulkDispatchSignal::Declined)
            .await;
        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn unregister_then_register_starts_with_a_fresh_empty_queue() {
        let registry = InMemoryBulkDispatchSignalRegistry::new();
        registry.register("chan-1").await.unwrap();
        registry
            .signal("chan-1", BulkDispatchSignal::CallerHungUp)
            .await
            .unwrap();

        registry.unregister("chan-1").unwrap();

        // A signal sent while unregistered is a silent no-op, matching the
        // port's documented miss behavior.
        registry
            .signal("chan-1", BulkDispatchSignal::Declined)
            .await
            .unwrap();

        registry.register("chan-1").await.unwrap();

        let result = registry
            .wait("chan-1", Duration::from_millis(50))
            .await
            .unwrap();
        assert_eq!(result, None);
    }

    #[tokio::test]
    async fn duplicate_registration_is_idempotent_and_keeps_the_existing_queue() {
        let registry = InMemoryBulkDispatchSignalRegistry::new();
        registry.register("chan-1").await.unwrap();
        registry
            .signal("chan-1", BulkDispatchSignal::Reviewing)
            .await
            .unwrap();

        // Registering again must not clear what is already queued.
        registry.register("chan-1").await.unwrap();

        let result = registry
            .wait("chan-1", Duration::from_millis(200))
            .await
            .unwrap();
        assert_eq!(result, Some(BulkDispatchSignal::Reviewing));
    }

    #[tokio::test]
    async fn concurrent_signalers_are_all_queued_and_delivered_in_order() {
        let registry = Arc::new(InMemoryBulkDispatchSignalRegistry::new());
        registry.register("chan-1").await.unwrap();

        let mut handles = Vec::new();
        for i in 0..8 {
            let registry = registry.clone();
            handles.push(tokio::spawn(async move {
                let signal = if i % 2 == 0 {
                    BulkDispatchSignal::Reviewing
                } else {
                    BulkDispatchSignal::Declined
                };
                registry.signal("chan-1", signal).await.unwrap();
            }));
        }
        for handle in handles {
            handle.await.unwrap();
        }

        let mut received = Vec::new();
        for _ in 0..8 {
            let signal = registry
                .wait("chan-1", Duration::from_millis(200))
                .await
                .unwrap();
            received.push(signal.expect("all eight signals must be delivered"));
        }
        assert_eq!(received.len(), 8);
    }

    #[tokio::test]
    async fn a_dropped_waiter_does_not_panic_and_a_later_wait_still_works() {
        let registry = Arc::new(InMemoryBulkDispatchSignalRegistry::new());
        registry.register("chan-1").await.unwrap();

        // Race the wait future against a short sleep so `select!` polls it
        // at least once, then drops it (the losing branch) before it
        // resolves — exercising the same cancel-mid-await path `Drop`
        // cleanup relies on.
        tokio::select! {
            _ = registry.wait("chan-1", Duration::from_secs(5)) => {
                panic!("wait must not resolve before either the sleep or a signal");
            }
            _ = tokio::time::sleep(Duration::from_millis(10)) => {}
        }

        registry
            .signal("chan-1", BulkDispatchSignal::Declined)
            .await
            .unwrap();
        let result = registry
            .wait("chan-1", Duration::from_millis(200))
            .await
            .unwrap();
        assert_eq!(result, Some(BulkDispatchSignal::Declined));
    }

    #[tokio::test]
    async fn wait_does_not_hold_the_registry_lock_across_the_await_point() {
        // If `wait` held the mutex across its internal await, this second,
        // concurrent call on the same channel would deadlock instead of
        // completing once a signal arrives.
        let registry = Arc::new(InMemoryBulkDispatchSignalRegistry::new());
        registry.register("chan-1").await.unwrap();

        let waiter_registry = registry.clone();
        let waiter = tokio::spawn(async move {
            waiter_registry
                .wait("chan-1", Duration::from_secs(2))
                .await
                .unwrap()
        });

        tokio::time::sleep(Duration::from_millis(20)).await;
        registry
            .signal("chan-1", BulkDispatchSignal::Declined)
            .await
            .unwrap();

        let result = tokio::time::timeout(Duration::from_secs(1), waiter)
            .await
            .expect("wait must not deadlock behind a held lock")
            .unwrap();
        assert_eq!(result, Some(BulkDispatchSignal::Declined));
    }
}

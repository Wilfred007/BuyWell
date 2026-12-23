//! Read access to the store settings that gate call waiting.

use kudicall_common::StoreId;

use crate::error::DomainError;

/// The store-level settings required to decide whether a busy call may queue.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoreCallSettings {
    /// Whether a busy store accepts another waiting caller.
    pub call_waiting_enabled: bool,
    /// Whether the store's queue feature is enabled.
    pub queue_enabled: bool,
    /// The maximum number of callers allowed to remain queued.
    pub max_queue_size: u32,
    /// How long a queued caller may wait before expiring.
    pub queue_timeout_seconds: u32,
}

/// Supplies the call-waiting gate for a store without exposing persistence types.
#[async_trait::async_trait]
pub trait StoreCallSettingsProvider: Send + Sync {
    /// Return the effective settings for `store_id`, or `None` when unconfigured.
    async fn get_for_store(
        &self,
        store_id: StoreId,
    ) -> Result<Option<StoreCallSettings>, DomainError>;
}

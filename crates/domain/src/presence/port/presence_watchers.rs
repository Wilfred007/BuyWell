//! The [`PresenceWatchers`] port: who asked about whom, so a change can be
//! pushed to them.

use async_trait::async_trait;
use kudicall_common::UserId;

use crate::error::DomainError;

/// Remembers which viewers have asked about which users.
///
/// A lookup registers the viewer as a watcher of the target. When the target's
/// presence changes, each watcher is re-authorised and sent a fresh snapshot.
/// Interest is soft state: it expires on its own and is cleared when the
/// viewer's last connection ends, and a client re-issues its lookups after a
/// reconnect.
#[async_trait]
pub trait PresenceWatchers: Send + Sync {
    /// `viewer` is now watching `target`. Idempotent; refreshes the expiry.
    async fn watch(&self, viewer: UserId, target: UserId) -> Result<(), DomainError>;

    /// Every viewer currently watching `target`.
    async fn watchers_of(&self, target: UserId) -> Result<Vec<UserId>, DomainError>;

    /// Every user `viewer` is currently watching.
    async fn watching(&self, viewer: UserId) -> Result<Vec<UserId>, DomainError>;

    /// Remove all of `viewer`'s watches, in both directions of the index.
    async fn clear_viewer(&self, viewer: UserId) -> Result<(), DomainError>;
}

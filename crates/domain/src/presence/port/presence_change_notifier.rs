//! The [`PresenceChangeNotifier`] port: tell people whose view of someone
//! changed because a privacy setting or a block changed.

use async_trait::async_trait;
use kudicall_common::UserId;

use crate::error::DomainError;

/// Pushes presence updates caused by a privacy change rather than by a user
/// coming online or going offline.
///
/// Both calls are best effort and run after the change is stored. A failure is
/// reported so the caller can log it, and must never undo the change.
#[async_trait]
pub trait PresenceChangeNotifier: Send + Sync {
    /// `user` turned presence sharing on or off. Their watchers get a snapshot
    /// built under the new setting, and, because the setting is mutual, `user`
    /// gets a refreshed snapshot of everyone they watch.
    async fn visibility_changed(&self, user: UserId) -> Result<(), DomainError>;

    /// A block between `a` and `b` was created or removed, in either direction.
    /// Each of the two who is watching the other gets a snapshot built under the
    /// new state. Other watchers are not touched: nothing changed for them.
    async fn pair_changed(&self, a: UserId, b: UserId) -> Result<(), DomainError>;
}

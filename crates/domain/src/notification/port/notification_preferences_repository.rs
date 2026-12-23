//! The [`NotificationPreferencesRepository`] port: per-user notification
//! preference reads and writes.

use kudicall_common::UserId;

use crate::error::DomainError;
use crate::notification::entity::NotificationPreferences;

/// Reads and writes a user's notification preferences.
#[async_trait::async_trait]
pub trait NotificationPreferencesRepository: Send + Sync {
    /// Reads the persisted row; falls back to
    /// [`NotificationPreferences::default_for`] in memory if none exists.
    /// Does **not** insert on read — unlike legacy's equivalent, which
    /// writes a row on first read. Avoids a write side effect on a read
    /// endpoint and a benign race between two concurrent first-reads;
    /// [`update`](Self::update) is the only writer.
    async fn get_or_default(&self, user_id: UserId)
        -> Result<NotificationPreferences, DomainError>;

    /// Upsert the full row. The caller has already merged any partial patch
    /// onto the current-or-default value — a full replace at the repository
    /// layer, same pattern as `UserRepository::save_profile`.
    async fn update(
        &self,
        prefs: &NotificationPreferences,
    ) -> Result<NotificationPreferences, DomainError>;
}

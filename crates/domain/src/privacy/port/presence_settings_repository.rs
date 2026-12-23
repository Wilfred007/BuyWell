//! The [`PresenceSettingsRepository`] port.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::UserId;

use crate::error::DomainError;
use crate::privacy::entity::PresenceSettings;

/// Reads and writes a user's presence-sharing setting.
#[async_trait]
pub trait PresenceSettingsRepository: Send + Sync {
    /// The saved setting, or [`PresenceSettings::default_for`] if none was
    /// ever saved. Never writes: reading a setting has no side effect.
    async fn get_or_default(&self, user_id: UserId) -> Result<PresenceSettings, DomainError>;

    /// Upserts the setting, stamping the write with `at`.
    async fn save(
        &self,
        settings: &PresenceSettings,
        at: DateTime<Utc>,
    ) -> Result<PresenceSettings, DomainError>;
}

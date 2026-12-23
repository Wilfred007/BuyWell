//! The [`LastSeenRepository`] port.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::UserId;

use crate::error::DomainError;

/// Durable last-seen times, one per user.
#[async_trait]
pub trait LastSeenRepository: Send + Sync {
    /// Record `at` as the user's last observed activity. Never moves backwards:
    /// an older time than the stored one is ignored, so a late or replayed write
    /// cannot make a user look less recently seen.
    async fn record(&self, user_id: UserId, at: DateTime<Utc>) -> Result<(), DomainError>;

    /// The user's last observed activity, or `None` if there is none.
    async fn get(&self, user_id: UserId) -> Result<Option<DateTime<Utc>>, DomainError>;
}

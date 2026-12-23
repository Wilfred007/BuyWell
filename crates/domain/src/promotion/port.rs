//! Ports the promotion leaderboard depends on.

use chrono::{DateTime, Utc};
use kudicall_common::UserId;

use super::entity::{ActivityEvent, LeaderboardEntry};
use super::value_object::ActivityActionType;
use crate::error::DomainError;

/// Persistence for the append-only activity log and the leaderboard
/// computed over it.
///
/// A failure recording an event must never fail the qualifying action
/// itself (sending a message, completing an order) — callers are expected
/// to log-and-swallow a `record` error, not propagate it.
#[async_trait::async_trait]
pub trait ActivityEventRepository: Send + Sync {
    /// Append one event.
    async fn record(&self, event: &ActivityEvent) -> Result<(), DomainError>;

    /// How many occurrences of `action` `user_id` already has recorded on
    /// the UTC calendar day containing `at` — checked against
    /// [`ActivityActionType::daily_cap`] before deciding whether a new
    /// occurrence should count.
    async fn count_on_day(
        &self,
        user_id: UserId,
        action: ActivityActionType,
        at: DateTime<Utc>,
    ) -> Result<u32, DomainError>;

    /// The top `limit` users by total points within
    /// `[window_start, window_end)`, ranked descending.
    ///
    /// This does **not** filter by KYC verification or any other
    /// eligibility rule — see `crate::promotion`'s module doc for why, and
    /// what a caller must do about it before treating a row as podium-
    /// worthy.
    async fn leaderboard(
        &self,
        window_start: DateTime<Utc>,
        window_end: DateTime<Utc>,
        limit: u32,
    ) -> Result<Vec<LeaderboardEntry>, DomainError>;
}

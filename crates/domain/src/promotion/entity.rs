//! Entities backing the promotion leaderboard: the append-only activity log
//! and the ranked view computed over it.

use chrono::{DateTime, Utc};
use kudicall_common::UserId;

use super::value_object::ActivityActionType;

/// One recorded occurrence of a qualifying promotion action.
///
/// This is a fact, not a mutable counter: the leaderboard is a sum over
/// these rows for a given window, which makes it recomputable and
/// auditable, and lets a later admin panel filter by any date range
/// without a schema change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityEvent {
    /// The user who performed the qualifying action.
    pub user_id: UserId,
    /// Which qualifying action this is.
    pub action: ActivityActionType,
    /// The points this occurrence is worth — [`ActivityActionType::points`]
    /// at the time it was recorded, snapshotted so a later change to the
    /// weight table does not silently rewrite history.
    pub points: i32,
    /// When the action occurred.
    pub occurred_at: DateTime<Utc>,
}

impl ActivityEvent {
    /// Build a new event, snapshotting `action`'s current point weight.
    pub fn new(user_id: UserId, action: ActivityActionType, occurred_at: DateTime<Utc>) -> Self {
        Self {
            user_id,
            action,
            points: action.points(),
            occurred_at,
        }
    }
}

/// One ranked row of the promotion leaderboard: a user's total points
/// within a window.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaderboardEntry {
    /// The user this row ranks.
    pub user_id: UserId,
    /// Their total points within the queried window.
    pub total_points: i64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn new_snapshots_the_action_s_current_point_weight() {
        let now = Utc.with_ymd_and_hms(2026, 9, 16, 0, 0, 0).unwrap();
        let event = ActivityEvent::new(UserId::generate(), ActivityActionType::StoreCreated, now);
        assert_eq!(event.points, ActivityActionType::StoreCreated.points());
    }
}

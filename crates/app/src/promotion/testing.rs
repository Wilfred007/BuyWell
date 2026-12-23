//! An in-memory [`ActivityEventRepository`] fake for use-case unit tests.

use std::sync::Mutex;

use async_trait::async_trait;
use chrono::{DateTime, Datelike, Utc};
use kudicall_common::UserId;
use kudicall_domain::error::DomainError;
use kudicall_domain::promotion::{
    ActivityActionType, ActivityEvent, ActivityEventRepository, LeaderboardEntry,
};

/// A real behavioral in-memory repository, not canned outcomes: caps and
/// leaderboard aggregation are computed over the same rows `record` wrote.
#[derive(Default)]
pub struct FakeActivityEventRepository {
    events: Mutex<Vec<ActivityEvent>>,
}

impl FakeActivityEventRepository {
    /// Seed one event directly, bypassing the daily-cap check — for tests
    /// that need existing history in place before exercising a use case.
    pub fn seed(&self, event: ActivityEvent) {
        self.events.lock().unwrap().push(event);
    }
}

#[async_trait]
impl ActivityEventRepository for FakeActivityEventRepository {
    async fn record(&self, event: &ActivityEvent) -> Result<(), DomainError> {
        self.events.lock().unwrap().push(event.clone());
        Ok(())
    }

    async fn count_on_day(
        &self,
        user_id: UserId,
        action: ActivityActionType,
        at: DateTime<Utc>,
    ) -> Result<u32, DomainError> {
        let events = self.events.lock().unwrap();
        Ok(events
            .iter()
            .filter(|event| {
                event.user_id == user_id
                    && event.action == action
                    && event.occurred_at.num_days_from_ce() == at.num_days_from_ce()
            })
            .count() as u32)
    }

    async fn leaderboard(
        &self,
        window_start: DateTime<Utc>,
        window_end: DateTime<Utc>,
        limit: u32,
    ) -> Result<Vec<LeaderboardEntry>, DomainError> {
        use std::collections::HashMap;

        let events = self.events.lock().unwrap();
        let mut totals: HashMap<UserId, i64> = HashMap::new();
        for event in events
            .iter()
            .filter(|event| event.occurred_at >= window_start && event.occurred_at < window_end)
        {
            *totals.entry(event.user_id).or_insert(0) += i64::from(event.points);
        }

        let mut ranked: Vec<LeaderboardEntry> = totals
            .into_iter()
            .map(|(user_id, total_points)| LeaderboardEntry {
                user_id,
                total_points,
            })
            .collect();
        ranked.sort_by(|a, b| b.total_points.cmp(&a.total_points));
        ranked.truncate(limit as usize);
        Ok(ranked)
    }
}

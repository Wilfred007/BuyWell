//! [`GetPromotionLeaderboard`]: the admin-facing read over the current
//! season's activity log.

use std::sync::Arc;

use kudicall_domain::promotion::{season, ActivityEventRepository, LeaderboardEntry};

use crate::error::UseCaseError;

/// Reads the top users by total points within the current promotion
/// season.
///
/// Does not filter by KYC verification or any other eligibility rule —
/// see `kudicall_domain::promotion`'s module doc for why not yet, and what
/// a caller must do before treating a row as podium-worthy.
pub struct GetPromotionLeaderboard {
    activity: Arc<dyn ActivityEventRepository>,
}

impl GetPromotionLeaderboard {
    /// Build the use case over the given repository.
    pub fn new(activity: Arc<dyn ActivityEventRepository>) -> Self {
        Self { activity }
    }

    /// The top `limit` users by total points within the current season.
    pub async fn execute(&self, limit: u32) -> Result<Vec<LeaderboardEntry>, UseCaseError> {
        Ok(self
            .activity
            .leaderboard(season::start(), season::end(), limit)
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::promotion::testing::FakeActivityEventRepository;
    use kudicall_common::UserId;
    use kudicall_domain::promotion::ActivityEvent;

    #[tokio::test]
    async fn ranks_the_top_scorers_within_the_season() {
        let repo = Arc::new(FakeActivityEventRepository::default());
        let leader = UserId::generate();
        let runner_up = UserId::generate();

        repo.seed(ActivityEvent {
            user_id: leader,
            action: kudicall_domain::promotion::ActivityActionType::StoreCreated,
            points: 25,
            occurred_at: season::start(),
        });
        repo.seed(ActivityEvent {
            user_id: runner_up,
            action: kudicall_domain::promotion::ActivityActionType::MessageSent,
            points: 1,
            occurred_at: season::start(),
        });

        let use_case = GetPromotionLeaderboard::new(repo);
        let leaderboard = use_case.execute(3).await.unwrap();

        assert_eq!(leaderboard[0].user_id, leader);
        assert_eq!(leaderboard[0].total_points, 25);
        assert_eq!(leaderboard[1].user_id, runner_up);
    }
}

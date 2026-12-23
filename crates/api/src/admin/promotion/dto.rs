//! DTOs for the admin promotion-leaderboard endpoint
//! (`/v1/admin/promotions/leaderboard`).

use kudicall_domain::promotion::LeaderboardEntry;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// How many top rows to return.
#[derive(Debug, Deserialize, ToSchema, utoipa::IntoParams)]
pub struct LeaderboardQuery {
    /// Defaults to 3 (a podium) when omitted.
    #[param(example = 3)]
    pub limit: Option<u32>,
}

impl LeaderboardQuery {
    /// The effective limit: `limit`, or 3 when not given.
    pub fn effective_limit(&self) -> u32 {
        self.limit.unwrap_or(3)
    }
}

/// One ranked row of the promotion leaderboard.
#[derive(Debug, Serialize, ToSchema)]
pub struct LeaderboardEntryResponse {
    /// Position within the returned list, 1-indexed.
    #[schema(example = 1)]
    pub rank: u32,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub user_id: String,
    /// Total points within the current season.
    #[schema(example = 47)]
    pub total_points: i64,
}

/// The top of the current season's promotion leaderboard.
///
/// Does not filter by KYC verification — see `kudicall_domain::promotion`'s
/// module doc. Confirm a candidate's KYC status independently before
/// treating a row as podium-worthy.
#[derive(Debug, Serialize, ToSchema)]
pub struct PromotionLeaderboardResponse {
    pub entries: Vec<LeaderboardEntryResponse>,
}

impl From<Vec<LeaderboardEntry>> for PromotionLeaderboardResponse {
    fn from(entries: Vec<LeaderboardEntry>) -> Self {
        Self {
            entries: entries
                .into_iter()
                .enumerate()
                .map(|(index, entry)| LeaderboardEntryResponse {
                    rank: index as u32 + 1,
                    user_id: entry.user_id.to_string(),
                    total_points: entry.total_points,
                })
                .collect(),
        }
    }
}

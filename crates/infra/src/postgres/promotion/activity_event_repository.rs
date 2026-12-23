//! `PgActivityEventRepository`: the Postgres adapter for the promotion
//! activity log and the leaderboard computed over it.

use async_trait::async_trait;
use chrono::{DateTime, Duration, NaiveTime, Utc};
use kudicall_common::UserId;
use kudicall_domain::error::DomainError;
use kudicall_domain::promotion::{
    ActivityActionType, ActivityEvent, ActivityEventRepository, LeaderboardEntry,
};
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`ActivityEventRepository`].
pub struct PgActivityEventRepository {
    pool: PgPool,
}

impl PgActivityEventRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

/// The `[start, end)` UTC calendar-day bounds containing `at`.
fn day_bounds(at: DateTime<Utc>) -> (DateTime<Utc>, DateTime<Utc>) {
    let start = at.date_naive().and_time(NaiveTime::MIN).and_utc();
    (start, start + Duration::days(1))
}

fn action_type_to_text(action: ActivityActionType) -> &'static str {
    action.as_str()
}

#[async_trait]
impl ActivityEventRepository for PgActivityEventRepository {
    async fn record(&self, event: &ActivityEvent) -> Result<(), DomainError> {
        sqlx::query!(
            r#"INSERT INTO activity_events (user_id, action_type, points, occurred_at)
               VALUES ($1, $2, $3, $4)"#,
            event.user_id.as_uuid(),
            action_type_to_text(event.action),
            event.points,
            event.occurred_at,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn count_on_day(
        &self,
        user_id: UserId,
        action: ActivityActionType,
        at: DateTime<Utc>,
    ) -> Result<u32, DomainError> {
        let (start, end) = day_bounds(at);
        let count = sqlx::query_scalar!(
            r#"SELECT COUNT(*) FROM activity_events
               WHERE user_id = $1 AND action_type = $2
                 AND occurred_at >= $3 AND occurred_at < $4"#,
            user_id.as_uuid(),
            action_type_to_text(action),
            start,
            end,
        )
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx)?
        .unwrap_or(0);
        Ok(u32::try_from(count).unwrap_or(u32::MAX))
    }

    async fn leaderboard(
        &self,
        window_start: DateTime<Utc>,
        window_end: DateTime<Utc>,
        limit: u32,
    ) -> Result<Vec<LeaderboardEntry>, DomainError> {
        let rows = sqlx::query!(
            r#"SELECT user_id, SUM(points)::BIGINT AS total_points
               FROM activity_events
               WHERE occurred_at >= $1 AND occurred_at < $2
               GROUP BY user_id
               ORDER BY total_points DESC
               LIMIT $3"#,
            window_start,
            window_end,
            i64::from(limit),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(rows
            .into_iter()
            .map(|row| LeaderboardEntry {
                user_id: UserId::from_uuid(row.user_id),
                total_points: row.total_points.unwrap_or(0),
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    async fn seed_user(pool: &PgPool, id: UserId) {
        sqlx::query!(
            "INSERT INTO users (id, phone_number) VALUES ($1, $2)",
            id.as_uuid(),
            format!("+234{}", &id.to_string()[..10]),
        )
        .execute(pool)
        .await
        .unwrap();
    }

    fn t0() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 9, 16, 12, 0, 0).unwrap()
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn count_on_day_only_counts_the_same_user_action_and_day(pool: PgPool) {
        let user = UserId::generate();
        seed_user(&pool, user).await;
        let repo = PgActivityEventRepository::new(pool);

        repo.record(&ActivityEvent::new(
            user,
            ActivityActionType::MessageSent,
            t0(),
        ))
        .await
        .unwrap();
        repo.record(&ActivityEvent::new(
            user,
            ActivityActionType::MessageSent,
            t0() + Duration::hours(1),
        ))
        .await
        .unwrap();
        // A different action, and a different day, must not count.
        repo.record(&ActivityEvent::new(
            user,
            ActivityActionType::CallConnected,
            t0(),
        ))
        .await
        .unwrap();
        repo.record(&ActivityEvent::new(
            user,
            ActivityActionType::MessageSent,
            t0() + Duration::days(1),
        ))
        .await
        .unwrap();

        let count = repo
            .count_on_day(user, ActivityActionType::MessageSent, t0())
            .await
            .unwrap();
        assert_eq!(count, 2);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn leaderboard_ranks_by_total_points_within_the_window(pool: PgPool) {
        let leader = UserId::generate();
        let runner_up = UserId::generate();
        seed_user(&pool, leader).await;
        seed_user(&pool, runner_up).await;
        let repo = PgActivityEventRepository::new(pool);

        repo.record(&ActivityEvent::new(
            leader,
            ActivityActionType::StoreCreated,
            t0(),
        ))
        .await
        .unwrap();
        repo.record(&ActivityEvent::new(
            runner_up,
            ActivityActionType::MessageSent,
            t0(),
        ))
        .await
        .unwrap();
        // Outside the window entirely — must not count.
        repo.record(&ActivityEvent::new(
            leader,
            ActivityActionType::StoreCreated,
            t0() - Duration::days(365),
        ))
        .await
        .unwrap();

        let board = repo
            .leaderboard(t0() - Duration::days(1), t0() + Duration::days(1), 3)
            .await
            .unwrap();

        assert_eq!(board[0].user_id, leader);
        assert_eq!(board[0].total_points, 25);
        assert_eq!(board[1].user_id, runner_up);
        assert_eq!(board[1].total_points, 1);
    }
}

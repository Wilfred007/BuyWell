//! `PgLastSeenRepository`: the Postgres adapter for stored last-seen times.
//!
//! Plain `sqlx::query`: no money column is involved.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::UserId;
use kudicall_domain::error::DomainError;
use kudicall_domain::presence::LastSeenRepository;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`LastSeenRepository`].
pub struct PgLastSeenRepository {
    pool: PgPool,
}

impl PgLastSeenRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl LastSeenRepository for PgLastSeenRepository {
    async fn record(&self, user_id: UserId, at: DateTime<Utc>) -> Result<(), DomainError> {
        // GREATEST so a late or replayed write can never make a user look less
        // recently seen.
        sqlx::query(
            "INSERT INTO user_presence (user_id, last_seen_at) VALUES ($1, $2) \
             ON CONFLICT (user_id) DO UPDATE \
             SET last_seen_at = GREATEST(user_presence.last_seen_at, EXCLUDED.last_seen_at)",
        )
        .bind(user_id.as_uuid())
        .bind(at)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn get(&self, user_id: UserId) -> Result<Option<DateTime<Utc>>, DomainError> {
        sqlx::query_scalar("SELECT last_seen_at FROM user_presence WHERE user_id = $1")
            .bind(user_id.as_uuid())
            .fetch_optional(&self.pool)
            .await
            .map_err(map_sqlx)
    }
}

#[cfg(test)]
mod tests {
    use chrono::{Duration, TimeZone};

    use super::*;
    use crate::postgres::privacy::fixture::user;

    fn t0() -> DateTime<Utc> {
        Utc.timestamp_opt(1_800_000_000, 0).unwrap()
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_user_with_no_activity_has_no_last_seen(pool: PgPool) {
        let u = user(&pool, 1).await;
        let repo = PgLastSeenRepository::new(pool);
        assert_eq!(repo.get(u).await.unwrap(), None);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn recording_stores_and_advances_the_time(pool: PgPool) {
        let u = user(&pool, 1).await;
        let repo = PgLastSeenRepository::new(pool);
        repo.record(u, t0()).await.unwrap();
        assert_eq!(repo.get(u).await.unwrap(), Some(t0()));
        repo.record(u, t0() + Duration::seconds(40)).await.unwrap();
        assert_eq!(
            repo.get(u).await.unwrap(),
            Some(t0() + Duration::seconds(40))
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn an_older_time_never_replaces_a_newer_one(pool: PgPool) {
        let u = user(&pool, 1).await;
        let repo = PgLastSeenRepository::new(pool);
        repo.record(u, t0() + Duration::seconds(60)).await.unwrap();
        repo.record(u, t0()).await.unwrap();
        assert_eq!(
            repo.get(u).await.unwrap(),
            Some(t0() + Duration::seconds(60))
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn users_do_not_share_a_last_seen(pool: PgPool) {
        let (a, b) = (user(&pool, 1).await, user(&pool, 2).await);
        let repo = PgLastSeenRepository::new(pool);
        repo.record(a, t0()).await.unwrap();
        assert_eq!(repo.get(b).await.unwrap(), None);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn deleting_the_user_removes_their_last_seen(pool: PgPool) {
        let u = user(&pool, 1).await;
        let repo = PgLastSeenRepository::new(pool.clone());
        repo.record(u, t0()).await.unwrap();
        sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(u.as_uuid())
            .execute(&pool)
            .await
            .unwrap();
        let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM user_presence")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(rows, 0);
    }
}

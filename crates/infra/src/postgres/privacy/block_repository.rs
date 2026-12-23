//! PostgreSQL user-block adapter.

use async_trait::async_trait;
use kudicall_common::UserId;
use kudicall_domain::privacy::{BlockRepository, UserBlock};
use kudicall_domain::DomainError;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// PostgreSQL-backed [`BlockRepository`].
pub struct PgBlockRepository {
    pool: PgPool,
}

impl PgBlockRepository {
    /// Wraps a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl BlockRepository for PgBlockRepository {
    async fn block(&self, block: &UserBlock) -> Result<UserBlock, DomainError> {
        // The no-op update makes RETURNING yield the existing row, so a
        // repeated block reports its original `created_at` instead of the new
        // request's.
        let row = sqlx::query!(
            r#"
            INSERT INTO user_blocks (blocker_id, blocked_id, created_at)
            VALUES ($1, $2, $3)
            ON CONFLICT (blocker_id, blocked_id)
            DO UPDATE SET blocker_id = user_blocks.blocker_id
            RETURNING blocker_id, blocked_id, created_at
            "#,
            block.blocker_id.as_uuid(),
            block.blocked_id.as_uuid(),
            block.created_at,
        )
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(UserBlock {
            blocker_id: UserId::from_uuid(row.blocker_id),
            blocked_id: UserId::from_uuid(row.blocked_id),
            created_at: row.created_at,
        })
    }

    async fn unblock(&self, blocker_id: UserId, blocked_id: UserId) -> Result<(), DomainError> {
        sqlx::query!(
            "DELETE FROM user_blocks WHERE blocker_id = $1 AND blocked_id = $2",
            blocker_id.as_uuid(),
            blocked_id.as_uuid(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn list_for_blocker(&self, blocker_id: UserId) -> Result<Vec<UserBlock>, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT blocker_id, blocked_id, created_at
            FROM user_blocks
            WHERE blocker_id = $1
            ORDER BY created_at DESC, blocked_id
            "#,
            blocker_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(rows
            .into_iter()
            .map(|row| UserBlock {
                blocker_id: UserId::from_uuid(row.blocker_id),
                blocked_id: UserId::from_uuid(row.blocked_id),
                created_at: row.created_at,
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Duration, Utc};

    use super::*;
    use crate::postgres::privacy::fixture::user;

    fn t(secs: i64) -> DateTime<Utc> {
        DateTime::from_timestamp(1_700_000_000, 0).expect("timestamp") + Duration::seconds(secs)
    }

    async fn count(pool: &PgPool) -> i64 {
        sqlx::query_scalar("SELECT COUNT(*) FROM user_blocks")
            .fetch_one(pool)
            .await
            .expect("count")
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn blocking_creates_a_row_and_returns_it(pool: PgPool) {
        let (a, b) = (user(&pool, 1).await, user(&pool, 2).await);
        let repo = PgBlockRepository::new(pool.clone());

        let saved = repo
            .block(&UserBlock::new(a, b, t(0)).unwrap())
            .await
            .unwrap();

        assert_eq!((saved.blocker_id, saved.blocked_id), (a, b));
        assert_eq!(saved.created_at, t(0));
        assert_eq!(count(&pool).await, 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn blocking_twice_keeps_one_row_and_the_first_timestamp(pool: PgPool) {
        let (a, b) = (user(&pool, 1).await, user(&pool, 2).await);
        let repo = PgBlockRepository::new(pool.clone());
        repo.block(&UserBlock::new(a, b, t(0)).unwrap())
            .await
            .unwrap();

        let again = repo
            .block(&UserBlock::new(a, b, t(99)).unwrap())
            .await
            .unwrap();

        assert_eq!(again.created_at, t(0));
        assert_eq!(count(&pool).await, 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn unblocking_removes_only_that_direction(pool: PgPool) {
        let (a, b) = (user(&pool, 1).await, user(&pool, 2).await);
        let repo = PgBlockRepository::new(pool.clone());
        repo.block(&UserBlock::new(a, b, t(0)).unwrap())
            .await
            .unwrap();
        repo.block(&UserBlock::new(b, a, t(1)).unwrap())
            .await
            .unwrap();

        repo.unblock(a, b).await.unwrap();

        assert!(repo.list_for_blocker(a).await.unwrap().is_empty());
        assert_eq!(repo.list_for_blocker(b).await.unwrap().len(), 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn unblocking_someone_never_blocked_succeeds(pool: PgPool) {
        let (a, b) = (user(&pool, 1).await, user(&pool, 2).await);
        let repo = PgBlockRepository::new(pool.clone());

        repo.unblock(a, b).await.unwrap();

        assert_eq!(count(&pool).await, 0);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn the_list_has_only_my_blocks_newest_first_and_never_blocks_against_me(pool: PgPool) {
        let (a, b, c, d) = (
            user(&pool, 1).await,
            user(&pool, 2).await,
            user(&pool, 3).await,
            user(&pool, 4).await,
        );
        let repo = PgBlockRepository::new(pool.clone());
        repo.block(&UserBlock::new(a, b, t(0)).unwrap())
            .await
            .unwrap();
        repo.block(&UserBlock::new(a, c, t(5)).unwrap())
            .await
            .unwrap();
        repo.block(&UserBlock::new(d, a, t(9)).unwrap())
            .await
            .unwrap();

        let mine = repo.list_for_blocker(a).await.unwrap();

        let blocked: Vec<UserId> = mine.iter().map(|x| x.blocked_id).collect();
        assert_eq!(blocked, vec![c, b]);
        assert!(mine.iter().all(|x| x.blocker_id == a));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn deleting_a_user_removes_blocks_in_both_columns(pool: PgPool) {
        let (a, b, c) = (
            user(&pool, 1).await,
            user(&pool, 2).await,
            user(&pool, 3).await,
        );
        let repo = PgBlockRepository::new(pool.clone());
        repo.block(&UserBlock::new(a, b, t(0)).unwrap())
            .await
            .unwrap();
        repo.block(&UserBlock::new(c, a, t(1)).unwrap())
            .await
            .unwrap();
        repo.block(&UserBlock::new(b, c, t(2)).unwrap())
            .await
            .unwrap();

        sqlx::query("DELETE FROM users WHERE id = $1")
            .bind(a.as_uuid())
            .execute(&pool)
            .await
            .unwrap();

        assert_eq!(count(&pool).await, 1);
        assert_eq!(repo.list_for_blocker(b).await.unwrap().len(), 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn the_database_itself_refuses_a_self_block(pool: PgPool) {
        let a = user(&pool, 1).await;

        let result = sqlx::query(
            "INSERT INTO user_blocks (blocker_id, blocked_id, created_at) VALUES ($1, $1, now())",
        )
        .bind(a.as_uuid())
        .execute(&pool)
        .await;

        assert!(result.is_err());
    }
}

//! `PgKeywordFavouriteRepository`: the Postgres adapter for a user's
//! favourited keywords.

use async_trait::async_trait;
use kudicall_common::{KeywordId, UserId};
use kudicall_domain::catalog::{Keyword, KeywordFavouriteRepository};
use kudicall_domain::error::DomainError;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`KeywordFavouriteRepository`].
pub struct PgKeywordFavouriteRepository {
    pool: PgPool,
}

impl PgKeywordFavouriteRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl KeywordFavouriteRepository for PgKeywordFavouriteRepository {
    async fn add(&self, user_id: UserId, keyword_id: KeywordId) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO keyword_favourites (keyword_id, user_id, created_at)
            VALUES ($1, $2, now())
            ON CONFLICT (keyword_id, user_id) DO NOTHING
            "#,
            keyword_id.as_uuid(),
            user_id.as_uuid(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn remove(&self, user_id: UserId, keyword_id: KeywordId) -> Result<(), DomainError> {
        // Idempotent by design (spec §3) — no rows_affected check. This is
        // the one repository in the codebase that deliberately skips the
        // not-found check every other `delete`/`remove` method has: a
        // favourite is a boolean relationship-edge, not a singular owned
        // resource.
        sqlx::query!(
            "DELETE FROM keyword_favourites WHERE keyword_id = $1 AND user_id = $2",
            keyword_id.as_uuid(),
            user_id.as_uuid(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<Keyword>, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT k.id, k.name, k.description, k.icon, k.image_url, k.is_active, k.created_at
            FROM keyword_favourites kf
            JOIN keywords k ON k.id = kf.keyword_id
            WHERE kf.user_id = $1
            ORDER BY kf.created_at DESC
            "#,
            user_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(rows
            .into_iter()
            .map(|row| Keyword {
                id: KeywordId::from_uuid(row.id),
                name: row.name,
                description: row.description,
                icon: row.icon,
                image_url: row.image_url,
                is_active: row.is_active,
                created_at: row.created_at,
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn insert_user(pool: &PgPool, id: UserId, phone: &str) {
        sqlx::query!(
            "INSERT INTO users (id, phone_number) VALUES ($1, $2)",
            id.as_uuid(),
            phone
        )
        .execute(pool)
        .await
        .unwrap();
    }

    async fn insert_keyword(pool: &PgPool, id: KeywordId, name: &str) {
        sqlx::query!(
            "INSERT INTO keywords (id, name) VALUES ($1, $2)",
            id.as_uuid(),
            name,
        )
        .execute(pool)
        .await
        .unwrap();
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn add_then_list_for_user_round_trips(pool: PgPool) {
        let user_id = UserId::generate();
        let keyword_id = KeywordId::generate();
        insert_user(&pool, user_id, "+2348012340000").await;
        insert_keyword(&pool, keyword_id, "Jollof Rice").await;
        let repo = PgKeywordFavouriteRepository::new(pool);

        repo.add(user_id, keyword_id).await.unwrap();
        let favourites = repo.list_for_user(user_id).await.unwrap();

        assert_eq!(favourites.len(), 1);
        assert_eq!(favourites[0].id, keyword_id);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn add_twice_does_not_duplicate(pool: PgPool) {
        let user_id = UserId::generate();
        let keyword_id = KeywordId::generate();
        insert_user(&pool, user_id, "+2348012340001").await;
        insert_keyword(&pool, keyword_id, "Jollof Rice").await;
        let repo = PgKeywordFavouriteRepository::new(pool);

        repo.add(user_id, keyword_id).await.unwrap();
        repo.add(user_id, keyword_id).await.unwrap();

        assert_eq!(repo.list_for_user(user_id).await.unwrap().len(), 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn remove_on_a_never_favourited_pair_is_ok(pool: PgPool) {
        let repo = PgKeywordFavouriteRepository::new(pool);
        repo.remove(UserId::generate(), KeywordId::generate())
            .await
            .unwrap();
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn remove_then_list_no_longer_includes_it(pool: PgPool) {
        let user_id = UserId::generate();
        let keyword_id = KeywordId::generate();
        insert_user(&pool, user_id, "+2348012340002").await;
        insert_keyword(&pool, keyword_id, "Jollof Rice").await;
        let repo = PgKeywordFavouriteRepository::new(pool);
        repo.add(user_id, keyword_id).await.unwrap();

        repo.remove(user_id, keyword_id).await.unwrap();

        assert!(repo.list_for_user(user_id).await.unwrap().is_empty());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn deleting_the_user_cascades(pool: PgPool) {
        let user_id = UserId::generate();
        let keyword_id = KeywordId::generate();
        insert_user(&pool, user_id, "+2348012340003").await;
        insert_keyword(&pool, keyword_id, "Jollof Rice").await;
        let repo = PgKeywordFavouriteRepository::new(pool);
        repo.add(user_id, keyword_id).await.unwrap();

        sqlx::query!("DELETE FROM users WHERE id = $1", user_id.as_uuid())
            .execute(&repo.pool)
            .await
            .unwrap();

        let row = sqlx::query!(
            r#"SELECT COUNT(*) AS "count!" FROM keyword_favourites WHERE user_id = $1"#,
            user_id.as_uuid(),
        )
        .fetch_one(&repo.pool)
        .await
        .unwrap();
        assert_eq!(row.count, 0);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn deleting_the_keyword_cascades(pool: PgPool) {
        let user_id = UserId::generate();
        let keyword_id = KeywordId::generate();
        insert_user(&pool, user_id, "+2348012340004").await;
        insert_keyword(&pool, keyword_id, "Jollof Rice").await;
        let repo = PgKeywordFavouriteRepository::new(pool);
        repo.add(user_id, keyword_id).await.unwrap();

        sqlx::query!("DELETE FROM keywords WHERE id = $1", keyword_id.as_uuid())
            .execute(&repo.pool)
            .await
            .unwrap();

        let row = sqlx::query!(
            r#"SELECT COUNT(*) AS "count!" FROM keyword_favourites WHERE keyword_id = $1"#,
            keyword_id.as_uuid(),
        )
        .fetch_one(&repo.pool)
        .await
        .unwrap();
        assert_eq!(row.count, 0);
    }
}

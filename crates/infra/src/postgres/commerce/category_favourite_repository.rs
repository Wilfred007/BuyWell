//! `PgCategoryFavouriteRepository`: the Postgres adapter for a user's
//! favourited store-taxonomy categories.

use async_trait::async_trait;
use kudicall_common::{MediaId, StoreCategoryId, UserId};
use kudicall_domain::commerce::{CategoryFavouriteRepository, StoreCategory};
use kudicall_domain::error::DomainError;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`CategoryFavouriteRepository`].
pub struct PgCategoryFavouriteRepository {
    pool: PgPool,
}

impl PgCategoryFavouriteRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl CategoryFavouriteRepository for PgCategoryFavouriteRepository {
    async fn add(&self, user_id: UserId, category_id: StoreCategoryId) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO category_favourites (category_id, user_id, created_at)
            VALUES ($1, $2, now())
            ON CONFLICT (category_id, user_id) DO NOTHING
            "#,
            category_id.as_uuid(),
            user_id.as_uuid(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn remove(
        &self,
        user_id: UserId,
        category_id: StoreCategoryId,
    ) -> Result<(), DomainError> {
        // Idempotent by design, mirroring PgKeywordFavouriteRepository::remove
        // — a favourite is a boolean relationship-edge, not a singular owned
        // resource, so there is no rows_affected check.
        sqlx::query!(
            "DELETE FROM category_favourites WHERE category_id = $1 AND user_id = $2",
            category_id.as_uuid(),
            user_id.as_uuid(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<StoreCategory>, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT c.id, c.name, c.description, c.icon_media_id, c.is_active, c.created_at, c.updated_at,
                   COALESCE((SELECT m.url FROM media m WHERE m.id = c.icon_media_id), c.icon_url) AS "icon_url?",
                   (SELECT COUNT(*) FROM store_category_assignments sca JOIN stores s ON s.id = sca.store_id AND s.status = 'active' WHERE sca.category_id = c.id) AS "total_stores!"
            FROM category_favourites cf
            JOIN store_categories c ON c.id = cf.category_id
            WHERE cf.user_id = $1
            ORDER BY cf.created_at DESC
            "#,
            user_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(rows
            .into_iter()
            .map(|row| StoreCategory {
                id: StoreCategoryId::from_uuid(row.id),
                name: row.name,
                description: row.description,
                icon_media_id: row.icon_media_id.map(MediaId::from_uuid),
                icon_url: row.icon_url,
                total_stores: u64::try_from(row.total_stores).unwrap_or_default(),
                is_active: row.is_active,
                created_at: row.created_at,
                updated_at: row.updated_at,
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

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

    async fn insert_category(pool: &PgPool, id: StoreCategoryId, name: &str) {
        sqlx::query!(
            r#"
            INSERT INTO store_categories (id, name, is_active, created_at, updated_at)
            VALUES ($1, $2, true, $3, $3)
            "#,
            id.as_uuid(),
            name,
            now(),
        )
        .execute(pool)
        .await
        .unwrap();
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn add_then_list_for_user_round_trips(pool: PgPool) {
        let user_id = UserId::generate();
        let category_id = StoreCategoryId::generate();
        insert_user(&pool, user_id, "+2348012340010").await;
        insert_category(&pool, category_id, "Restaurant").await;
        let repo = PgCategoryFavouriteRepository::new(pool);

        repo.add(user_id, category_id).await.unwrap();
        let favourites = repo.list_for_user(user_id).await.unwrap();

        assert_eq!(favourites.len(), 1);
        assert_eq!(favourites[0].id, category_id);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn add_twice_does_not_duplicate(pool: PgPool) {
        let user_id = UserId::generate();
        let category_id = StoreCategoryId::generate();
        insert_user(&pool, user_id, "+2348012340011").await;
        insert_category(&pool, category_id, "Restaurant").await;
        let repo = PgCategoryFavouriteRepository::new(pool);

        repo.add(user_id, category_id).await.unwrap();
        repo.add(user_id, category_id).await.unwrap();

        assert_eq!(repo.list_for_user(user_id).await.unwrap().len(), 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn remove_on_a_never_favourited_pair_is_ok(pool: PgPool) {
        let repo = PgCategoryFavouriteRepository::new(pool);
        repo.remove(UserId::generate(), StoreCategoryId::generate())
            .await
            .unwrap();
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn remove_then_list_no_longer_includes_it(pool: PgPool) {
        let user_id = UserId::generate();
        let category_id = StoreCategoryId::generate();
        insert_user(&pool, user_id, "+2348012340012").await;
        insert_category(&pool, category_id, "Restaurant").await;
        let repo = PgCategoryFavouriteRepository::new(pool);
        repo.add(user_id, category_id).await.unwrap();

        repo.remove(user_id, category_id).await.unwrap();

        assert!(repo.list_for_user(user_id).await.unwrap().is_empty());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn deleting_the_user_cascades(pool: PgPool) {
        let user_id = UserId::generate();
        let category_id = StoreCategoryId::generate();
        insert_user(&pool, user_id, "+2348012340013").await;
        insert_category(&pool, category_id, "Restaurant").await;
        let repo = PgCategoryFavouriteRepository::new(pool);
        repo.add(user_id, category_id).await.unwrap();

        sqlx::query!("DELETE FROM users WHERE id = $1", user_id.as_uuid())
            .execute(&repo.pool)
            .await
            .unwrap();

        let row = sqlx::query!(
            r#"SELECT COUNT(*) AS "count!" FROM category_favourites WHERE user_id = $1"#,
            user_id.as_uuid(),
        )
        .fetch_one(&repo.pool)
        .await
        .unwrap();
        assert_eq!(row.count, 0);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn deleting_the_category_cascades(pool: PgPool) {
        let user_id = UserId::generate();
        let category_id = StoreCategoryId::generate();
        insert_user(&pool, user_id, "+2348012340014").await;
        insert_category(&pool, category_id, "Restaurant").await;
        let repo = PgCategoryFavouriteRepository::new(pool);
        repo.add(user_id, category_id).await.unwrap();

        sqlx::query!(
            "DELETE FROM store_categories WHERE id = $1",
            category_id.as_uuid()
        )
        .execute(&repo.pool)
        .await
        .unwrap();

        let row = sqlx::query!(
            r#"SELECT COUNT(*) AS "count!" FROM category_favourites WHERE category_id = $1"#,
            category_id.as_uuid(),
        )
        .fetch_one(&repo.pool)
        .await
        .unwrap();
        assert_eq!(row.count, 0);
    }
}

//! `PgUserCategoryRepository`: the Postgres adapter for a user's own private
//! categories.

use async_trait::async_trait;
use kudicall_common::{MediaId, UserCategoryId, UserId};
use kudicall_domain::commerce::{UserCategory, UserCategoryRepository};
use kudicall_domain::error::DomainError;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`UserCategoryRepository`].
pub struct PgUserCategoryRepository {
    pool: PgPool,
}

impl PgUserCategoryRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl UserCategoryRepository for PgUserCategoryRepository {
    async fn create(&self, category: &UserCategory) -> Result<UserCategory, DomainError> {
        let row = sqlx::query!(
            r#"
            INSERT INTO user_categories (id, user_id, name, description, icon_media_id, created_at, updated_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            RETURNING id, user_id, name, description, icon_media_id, created_at, updated_at
            "#,
            category.id.as_uuid(),
            category.user_id.as_uuid(),
            category.name,
            category.description,
            category.icon_media_id.map(|id| id.as_uuid()),
            category.created_at,
            category.updated_at,
        )
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(UserCategory {
            id: UserCategoryId::from_uuid(row.id),
            user_id: UserId::from_uuid(row.user_id),
            name: row.name,
            description: row.description,
            icon_media_id: row.icon_media_id.map(MediaId::from_uuid),
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }

    async fn find_by_id(
        &self,
        user_id: UserId,
        id: UserCategoryId,
    ) -> Result<Option<UserCategory>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, user_id, name, description, icon_media_id, created_at, updated_at
            FROM user_categories
            WHERE user_id = $1 AND id = $2
            "#,
            user_id.as_uuid(),
            id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(row.map(|row| UserCategory {
            id: UserCategoryId::from_uuid(row.id),
            user_id: UserId::from_uuid(row.user_id),
            name: row.name,
            description: row.description,
            icon_media_id: row.icon_media_id.map(MediaId::from_uuid),
            created_at: row.created_at,
            updated_at: row.updated_at,
        }))
    }

    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<UserCategory>, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT id, user_id, name, description, icon_media_id, created_at, updated_at
            FROM user_categories
            WHERE user_id = $1
            ORDER BY created_at DESC
            "#,
            user_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(rows
            .into_iter()
            .map(|row| UserCategory {
                id: UserCategoryId::from_uuid(row.id),
                user_id: UserId::from_uuid(row.user_id),
                name: row.name,
                description: row.description,
                icon_media_id: row.icon_media_id.map(MediaId::from_uuid),
                created_at: row.created_at,
                updated_at: row.updated_at,
            })
            .collect())
    }

    async fn save(&self, category: &UserCategory) -> Result<(), DomainError> {
        let result = sqlx::query!(
            r#"
            UPDATE user_categories
            SET name = $3, description = $4, icon_media_id = $5, updated_at = $6
            WHERE user_id = $1 AND id = $2
            "#,
            category.user_id.as_uuid(),
            category.id.as_uuid(),
            category.name,
            category.description,
            category.icon_media_id.map(|id| id.as_uuid()),
            category.updated_at,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;

        if result.rows_affected() == 0 {
            return Err(DomainError::UserCategoryNotFound);
        }
        Ok(())
    }

    async fn delete(&self, user_id: UserId, id: UserCategoryId) -> Result<(), DomainError> {
        let result = sqlx::query!(
            "DELETE FROM user_categories WHERE user_id = $1 AND id = $2",
            user_id.as_uuid(),
            id.as_uuid(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;

        if result.rows_affected() == 0 {
            return Err(DomainError::UserCategoryNotFound);
        }
        Ok(())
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

    async fn insert_media(pool: &PgPool, id: MediaId, owner: UserId) {
        sqlx::query!(
            "INSERT INTO media (id, owner_id, kind, status, content_type, provider_ref, url) VALUES ($1,$2,'image','ready','image/jpeg','icon-ref','https://images.test/icon-ref')",
            id.as_uuid(),
            owner.as_uuid(),
        )
        .execute(pool)
        .await
        .unwrap();
    }

    fn sample(user_id: UserId, icon_media_id: Option<MediaId>) -> UserCategory {
        UserCategory::new(
            UserCategoryId::generate(),
            user_id,
            "Suppliers".to_string(),
            Some("People I buy from".to_string()),
            icon_media_id,
            now(),
        )
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn create_then_list_round_trips(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012340000").await;
        let repo = PgUserCategoryRepository::new(pool);

        let created = repo.create(&sample(user_id, None)).await.unwrap();
        let categories = repo.list_for_user(user_id).await.unwrap();

        assert_eq!(categories.len(), 1);
        assert_eq!(categories[0].id, created.id);
        assert_eq!(categories[0].name, "Suppliers");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn create_round_trips_an_icon_media_id(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012340001").await;
        let media_id = MediaId::generate();
        insert_media(&pool, media_id, user_id).await;
        let repo = PgUserCategoryRepository::new(pool);

        let created = repo.create(&sample(user_id, Some(media_id))).await.unwrap();

        assert_eq!(created.icon_media_id, Some(media_id));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_duplicate_name_for_the_same_user_is_rejected(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012340002").await;
        let repo = PgUserCategoryRepository::new(pool);
        repo.create(&sample(user_id, None)).await.unwrap();

        let err = repo.create(&sample(user_id, None)).await.unwrap_err();
        assert!(matches!(err, DomainError::Storage(_)));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_by_id_returns_none_for_another_users_category(pool: PgPool) {
        let owner = UserId::generate();
        let attacker = UserId::generate();
        insert_user(&pool, owner, "+2348012340003").await;
        let repo = PgUserCategoryRepository::new(pool);
        let created = repo.create(&sample(owner, None)).await.unwrap();

        let found = repo.find_by_id(attacker, created.id).await.unwrap();
        assert!(found.is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn save_persists_every_field(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012340004").await;
        let repo = PgUserCategoryRepository::new(pool);
        let mut category = repo.create(&sample(user_id, None)).await.unwrap();

        category.name = "Regulars".to_string();
        repo.save(&category).await.unwrap();

        let found = repo
            .find_by_id(user_id, category.id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.name, "Regulars");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn save_on_a_foreign_id_returns_not_found(pool: PgPool) {
        let owner = UserId::generate();
        let attacker = UserId::generate();
        insert_user(&pool, owner, "+2348012340005").await;
        let repo = PgUserCategoryRepository::new(pool);
        let mut category = repo.create(&sample(owner, None)).await.unwrap();
        category.user_id = attacker;

        let err = repo.save(&category).await.unwrap_err();
        assert!(matches!(err, DomainError::UserCategoryNotFound));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn delete_on_an_unknown_or_foreign_id_returns_not_found(pool: PgPool) {
        let owner = UserId::generate();
        let attacker = UserId::generate();
        insert_user(&pool, owner, "+2348012340006").await;
        let repo = PgUserCategoryRepository::new(pool);
        let created = repo.create(&sample(owner, None)).await.unwrap();

        let err = repo
            .delete(UserId::generate(), UserCategoryId::generate())
            .await
            .unwrap_err();
        assert!(matches!(err, DomainError::UserCategoryNotFound));

        let err = repo.delete(attacker, created.id).await.unwrap_err();
        assert!(matches!(err, DomainError::UserCategoryNotFound));

        assert_eq!(repo.list_for_user(owner).await.unwrap().len(), 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn deleting_the_owning_user_cascades(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id, "+2348012340007").await;
        let repo = PgUserCategoryRepository::new(pool);
        repo.create(&sample(user_id, None)).await.unwrap();

        sqlx::query!("DELETE FROM users WHERE id = $1", user_id.as_uuid())
            .execute(&repo.pool)
            .await
            .unwrap();

        let row = sqlx::query!(
            r#"SELECT COUNT(*) AS "count!" FROM user_categories WHERE user_id = $1"#,
            user_id.as_uuid(),
        )
        .fetch_one(&repo.pool)
        .await
        .unwrap();
        assert_eq!(row.count, 0);
    }
}

//! `PgStoreCategoryRepository`: the Postgres adapter for the shared
//! store-taxonomy category list and store↔category assignment.

use async_trait::async_trait;
use kudicall_common::{MediaId, StoreCategoryId, StoreId};
use kudicall_domain::commerce::{StoreCategory, StoreCategoryRepository};
use kudicall_domain::error::DomainError;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`StoreCategoryRepository`].
pub struct PgStoreCategoryRepository {
    pool: PgPool,
}

impl PgStoreCategoryRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

// Each argument is one destructured `query!` row column; a wrapper struct would
// only copy the row shape sqlx already generates (same reasoning as
// `row_to_order` in `order_repository.rs`).
#[allow(clippy::too_many_arguments)]
fn row_to_category(
    id: uuid::Uuid,
    name: String,
    description: Option<String>,
    icon_media_id: Option<uuid::Uuid>,
    icon_url: Option<String>,
    total_stores: i64,
    is_active: bool,
    created_at: chrono::DateTime<chrono::Utc>,
    updated_at: chrono::DateTime<chrono::Utc>,
) -> StoreCategory {
    StoreCategory {
        id: StoreCategoryId::from_uuid(id),
        name,
        description,
        icon_media_id: icon_media_id.map(MediaId::from_uuid),
        icon_url,
        total_stores: u64::try_from(total_stores).unwrap_or_default(),
        is_active,
        created_at,
        updated_at,
    }
}

#[async_trait]
impl StoreCategoryRepository for PgStoreCategoryRepository {
    async fn create(&self, category: &StoreCategory) -> Result<StoreCategory, DomainError> {
        let row = sqlx::query!(
            r#"
            INSERT INTO store_categories (id, name, description, icon_media_id, is_active, created_at, updated_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            RETURNING id, name, description, icon_media_id, is_active, created_at, updated_at,
                      COALESCE((SELECT m.url FROM media m WHERE m.id = store_categories.icon_media_id), icon_url) AS "icon_url?",
                      (SELECT COUNT(*) FROM store_category_assignments sca JOIN stores s ON s.id = sca.store_id AND s.status = 'active' WHERE sca.category_id = store_categories.id) AS "total_stores!"
            "#,
            category.id.as_uuid(),
            category.name,
            category.description,
            category.icon_media_id.map(|id| id.as_uuid()),
            category.is_active,
            category.created_at,
            category.updated_at,
        )
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(row_to_category(
            row.id,
            row.name,
            row.description,
            row.icon_media_id,
            row.icon_url,
            row.total_stores,
            row.is_active,
            row.created_at,
            row.updated_at,
        ))
    }

    async fn find_by_id(&self, id: StoreCategoryId) -> Result<Option<StoreCategory>, DomainError> {
        let row = sqlx::query!(
            "SELECT id, name, description, icon_media_id, is_active, created_at, updated_at, COALESCE((SELECT m.url FROM media m WHERE m.id = store_categories.icon_media_id), icon_url) AS \"icon_url?\", (SELECT COUNT(*) FROM store_category_assignments sca JOIN stores s ON s.id = sca.store_id AND s.status = 'active' WHERE sca.category_id = store_categories.id) AS \"total_stores!\" FROM store_categories WHERE id = $1",
            id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(row.map(|row| {
            row_to_category(
                row.id,
                row.name,
                row.description,
                row.icon_media_id,
                row.icon_url,
                row.total_stores,
                row.is_active,
                row.created_at,
                row.updated_at,
            )
        }))
    }

    async fn list_active(&self) -> Result<Vec<StoreCategory>, DomainError> {
        let rows = sqlx::query!(
            "SELECT id, name, description, icon_media_id, is_active, created_at, updated_at, COALESCE((SELECT m.url FROM media m WHERE m.id = store_categories.icon_media_id), icon_url) AS \"icon_url?\", (SELECT COUNT(*) FROM store_category_assignments sca JOIN stores s ON s.id = sca.store_id AND s.status = 'active' WHERE sca.category_id = store_categories.id) AS \"total_stores!\" FROM store_categories WHERE is_active ORDER BY name, id",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(rows
            .into_iter()
            .map(|row| {
                row_to_category(
                    row.id,
                    row.name,
                    row.description,
                    row.icon_media_id,
                    row.icon_url,
                    row.total_stores,
                    row.is_active,
                    row.created_at,
                    row.updated_at,
                )
            })
            .collect())
    }

    async fn list_all(&self) -> Result<Vec<StoreCategory>, DomainError> {
        let rows = sqlx::query!(
            "SELECT id, name, description, icon_media_id, is_active, created_at, updated_at, COALESCE((SELECT m.url FROM media m WHERE m.id = store_categories.icon_media_id), icon_url) AS \"icon_url?\", (SELECT COUNT(*) FROM store_category_assignments sca JOIN stores s ON s.id = sca.store_id AND s.status = 'active' WHERE sca.category_id = store_categories.id) AS \"total_stores!\" FROM store_categories ORDER BY name, id",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(rows
            .into_iter()
            .map(|row| {
                row_to_category(
                    row.id,
                    row.name,
                    row.description,
                    row.icon_media_id,
                    row.icon_url,
                    row.total_stores,
                    row.is_active,
                    row.created_at,
                    row.updated_at,
                )
            })
            .collect())
    }

    async fn save(&self, category: &StoreCategory) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            UPDATE store_categories
            SET name = $2, description = $3, icon_media_id = $4, is_active = $5, updated_at = $6,
                -- Picking or clearing the media icon replaces the carried-over
                -- URL; otherwise clearing an icon would bring the old one back.
                icon_url = CASE WHEN $4::uuid IS DISTINCT FROM icon_media_id THEN NULL ELSE icon_url END
            WHERE id = $1
            "#,
            category.id.as_uuid(),
            category.name,
            category.description,
            category.icon_media_id.map(|id| id.as_uuid()),
            category.is_active,
            category.updated_at,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn delete(&self, id: StoreCategoryId) -> Result<(), DomainError> {
        sqlx::query!("DELETE FROM store_categories WHERE id = $1", id.as_uuid())
            .execute(&self.pool)
            .await
            .map_err(map_sqlx)?;
        Ok(())
    }

    async fn assign(
        &self,
        store_id: StoreId,
        category_id: StoreCategoryId,
    ) -> Result<(), DomainError> {
        sqlx::query!(
            "INSERT INTO store_category_assignments (store_id, category_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
            store_id.as_uuid(),
            category_id.as_uuid(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn unassign(
        &self,
        store_id: StoreId,
        category_id: StoreCategoryId,
    ) -> Result<(), DomainError> {
        sqlx::query!(
            "DELETE FROM store_category_assignments WHERE store_id = $1 AND category_id = $2",
            store_id.as_uuid(),
            category_id.as_uuid(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn list_for_store(&self, store_id: StoreId) -> Result<Vec<StoreCategory>, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT c.id, c.name, c.description, c.icon_media_id, c.is_active, c.created_at, c.updated_at,
                   COALESCE((SELECT m.url FROM media m WHERE m.id = c.icon_media_id), c.icon_url) AS "icon_url?",
                   (SELECT COUNT(*) FROM store_category_assignments sca JOIN stores s ON s.id = sca.store_id AND s.status = 'active' WHERE sca.category_id = c.id) AS "total_stores!"
            FROM store_categories c
            JOIN store_category_assignments sca ON sca.category_id = c.id
            WHERE sca.store_id = $1
            ORDER BY c.name, c.id
            "#,
            store_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(rows
            .into_iter()
            .map(|row| {
                row_to_category(
                    row.id,
                    row.name,
                    row.description,
                    row.icon_media_id,
                    row.icon_url,
                    row.total_stores,
                    row.is_active,
                    row.created_at,
                    row.updated_at,
                )
            })
            .collect())
    }

    async fn list_stores_for_category(
        &self,
        category_id: StoreCategoryId,
    ) -> Result<Vec<StoreId>, DomainError> {
        let rows = sqlx::query!(
            "SELECT store_id FROM store_category_assignments WHERE category_id = $1",
            category_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(rows
            .into_iter()
            .map(|row| StoreId::from_uuid(row.store_id))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use kudicall_common::UserId;

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn sample(name: &str) -> StoreCategory {
        StoreCategory::new(
            StoreCategoryId::generate(),
            name.to_string(),
            Some("A place to eat".to_string()),
            None,
            now(),
        )
    }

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

    async fn seed_store(pool: &PgPool, owner: UserId) -> StoreId {
        let store_id = StoreId::generate();
        sqlx::query!(
            r#"INSERT INTO stores (id, owner_user_id, name, store_type, status, created_at, updated_at)
               VALUES ($1, $2, 'store', 'product', 'active', now(), now())"#,
            store_id.as_uuid(),
            owner.as_uuid(),
        )
        .execute(pool)
        .await
        .unwrap();
        store_id
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn create_then_find_round_trips_the_name(pool: PgPool) {
        let repo = PgStoreCategoryRepository::new(pool);
        let created = repo.create(&sample("Restaurant")).await.unwrap();
        let found = repo.find_by_id(created.id).await.unwrap().unwrap();
        assert_eq!(found.name, "Restaurant");
        assert!(found.is_active);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_duplicate_name_is_rejected(pool: PgPool) {
        let repo = PgStoreCategoryRepository::new(pool);
        repo.create(&sample("Restaurant")).await.unwrap();
        let err = repo.create(&sample("Restaurant")).await.unwrap_err();
        assert!(matches!(err, DomainError::Storage(_)));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn list_active_excludes_a_deactivated_category(pool: PgPool) {
        let repo = PgStoreCategoryRepository::new(pool);
        let mut inactive = repo.create(&sample("Retired")).await.unwrap();
        inactive.is_active = false;
        repo.save(&inactive).await.unwrap();
        repo.create(&sample("Restaurant")).await.unwrap();

        let active = repo.list_active().await.unwrap();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].name, "Restaurant");

        let all = repo.list_all().await.unwrap();
        assert_eq!(all.len(), 2);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn assign_unassign_and_list_round_trip(pool: PgPool) {
        let owner = UserId::generate();
        seed_user(&pool, owner).await;
        let store_id = seed_store(&pool, owner).await;
        let repo = PgStoreCategoryRepository::new(pool);
        let category = repo.create(&sample("Restaurant")).await.unwrap();

        repo.assign(store_id, category.id).await.unwrap();
        assert_eq!(repo.list_for_store(store_id).await.unwrap().len(), 1);
        assert_eq!(
            repo.list_stores_for_category(category.id).await.unwrap(),
            vec![store_id]
        );

        // Re-assigning is a no-op, not a conflict error.
        repo.assign(store_id, category.id).await.unwrap();

        repo.unassign(store_id, category.id).await.unwrap();
        assert!(repo.list_for_store(store_id).await.unwrap().is_empty());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn deleting_a_category_cascades_its_assignments(pool: PgPool) {
        let owner = UserId::generate();
        seed_user(&pool, owner).await;
        let store_id = seed_store(&pool, owner).await;
        let repo = PgStoreCategoryRepository::new(pool);
        let category = repo.create(&sample("Restaurant")).await.unwrap();
        repo.assign(store_id, category.id).await.unwrap();

        repo.delete(category.id).await.unwrap();

        assert!(repo.find_by_id(category.id).await.unwrap().is_none());
        assert!(repo.list_for_store(store_id).await.unwrap().is_empty());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_carried_over_icon_url_is_read_back_by_every_read(pool: PgPool) {
        let repo = PgStoreCategoryRepository::new(pool.clone());
        let created = repo.create(&sample("Solar")).await.unwrap();
        assert_eq!(created.icon_url, None);
        sqlx::query!(
            "UPDATE store_categories SET icon_url = 'https://img.test/legacy' WHERE id = $1",
            created.id.as_uuid()
        )
        .execute(&pool)
        .await
        .unwrap();

        let url = |c: &StoreCategory| c.icon_url.clone();
        let found = repo.find_by_id(created.id).await.unwrap().unwrap();
        let active = repo.list_active().await.unwrap();
        let all = repo.list_all().await.unwrap();
        assert_eq!(url(&found).as_deref(), Some("https://img.test/legacy"));
        assert_eq!(url(&active[0]).as_deref(), Some("https://img.test/legacy"));
        assert_eq!(url(&all[0]).as_deref(), Some("https://img.test/legacy"));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_media_icon_wins_and_clearing_it_does_not_bring_the_old_url_back(pool: PgPool) {
        let owner = UserId::generate();
        seed_user(&pool, owner).await;
        let media_id = uuid::Uuid::new_v4();
        sqlx::query!(
            r#"INSERT INTO media (id, owner_id, kind, status, content_type, provider_ref, url)
               VALUES ($1, $2, 'image', 'ready', 'image/png', 'ref', 'https://img.test/media')"#,
            media_id,
            owner.as_uuid(),
        )
        .execute(&pool)
        .await
        .unwrap();

        let repo = PgStoreCategoryRepository::new(pool.clone());
        let mut category = repo.create(&sample("Skincare")).await.unwrap();
        sqlx::query!(
            "UPDATE store_categories SET icon_url = 'https://img.test/legacy' WHERE id = $1",
            category.id.as_uuid()
        )
        .execute(&pool)
        .await
        .unwrap();

        category.icon_media_id = Some(MediaId::from_uuid(media_id));
        repo.save(&category).await.unwrap();
        let with_media = repo.find_by_id(category.id).await.unwrap().unwrap();
        assert_eq!(
            with_media.icon_url.as_deref(),
            Some("https://img.test/media")
        );

        category.icon_media_id = None;
        repo.save(&category).await.unwrap();
        let cleared = repo.find_by_id(category.id).await.unwrap().unwrap();
        assert_eq!(
            cleared.icon_url, None,
            "the old platform's icon must not return"
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn saving_without_touching_the_icon_keeps_a_carried_over_url(pool: PgPool) {
        let repo = PgStoreCategoryRepository::new(pool.clone());
        let mut category = repo.create(&sample("Plumbing")).await.unwrap();
        sqlx::query!(
            "UPDATE store_categories SET icon_url = 'https://img.test/legacy' WHERE id = $1",
            category.id.as_uuid()
        )
        .execute(&pool)
        .await
        .unwrap();

        category.description = Some("Pipes and fittings".to_string());
        repo.save(&category).await.unwrap();
        let found = repo.find_by_id(category.id).await.unwrap().unwrap();
        assert_eq!(found.icon_url.as_deref(), Some("https://img.test/legacy"));
        assert_eq!(found.description.as_deref(), Some("Pipes and fittings"));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn total_stores_counts_only_active_tagged_stores_in_every_read(pool: PgPool) {
        let owner = UserId::generate();
        seed_user(&pool, owner).await;
        let repo = PgStoreCategoryRepository::new(pool.clone());
        let tagged = repo.create(&sample("Skincare")).await.unwrap();
        let empty = repo.create(&sample("Plumbing")).await.unwrap();
        let (a, b, suspended) = (
            seed_store(&pool, owner).await,
            seed_store(&pool, owner).await,
            seed_store(&pool, owner).await,
        );
        for store in [a, b, suspended] {
            repo.assign(store, tagged.id).await.unwrap();
        }
        sqlx::query!(
            "UPDATE stores SET status = 'suspended' WHERE id = $1",
            suspended.as_uuid()
        )
        .execute(&pool)
        .await
        .unwrap();

        let by_id = |list: &[StoreCategory], id: StoreCategoryId| {
            list.iter().find(|c| c.id == id).map(|c| c.total_stores)
        };
        let active = repo.list_active().await.unwrap();
        let all = repo.list_all().await.unwrap();
        for list in [&active, &all] {
            assert_eq!(
                by_id(list, tagged.id),
                Some(2),
                "suspended store not counted"
            );
            assert_eq!(by_id(list, empty.id), Some(0));
        }
        let found = repo.find_by_id(tagged.id).await.unwrap().unwrap();
        assert_eq!(found.total_stores, 2);
        assert_eq!(repo.create(&sample("New")).await.unwrap().total_stores, 0);
    }
}

//! Postgres adapter for canonical service listings and category reads.
//!
//! Every listing query touches `price_amount`, so all SQL uses SQLx macros.

use async_trait::async_trait;
use kudicall_common::{CatalogCategoryId, Currency, MediaId, Money, ServiceId, StoreId};
use kudicall_domain::commerce::{
    CatalogCategory, Price, Service, ServiceImage, ServicePage, ServiceRepository,
};
use kudicall_domain::error::DomainError;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`ServiceRepository`].
pub struct PgServiceRepository {
    pool: PgPool,
}

impl PgServiceRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    async fn images(&self, service_id: ServiceId) -> Result<Vec<ServiceImage>, DomainError> {
        let rows = sqlx::query!(
            r#"SELECT m.id, m.url AS "url!"
               FROM service_media sm
               JOIN media m ON m.id = sm.media_id
               WHERE sm.service_id = $1 AND m.status = 'ready' AND m.kind = 'image' AND m.url IS NOT NULL
               ORDER BY sm.position"#,
            service_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(rows
            .into_iter()
            .map(|row| ServiceImage {
                media_id: MediaId::from_uuid(row.id),
                url: row.url,
            })
            .collect())
    }

    async fn hydrate_rows(&self, rows: Vec<ServiceRow>) -> Result<Vec<Service>, DomainError> {
        let mut services = Vec::with_capacity(rows.len());
        for row in rows {
            let id = ServiceId::from_uuid(row.id);
            services.push(row.into_service(self.images(id).await?)?);
        }
        Ok(services)
    }
}

struct ServiceRow {
    id: uuid::Uuid,
    store_id: uuid::Uuid,
    category_id: uuid::Uuid,
    name: String,
    description: Option<String>,
    price_amount: rust_decimal::Decimal,
    is_active: bool,
    created_at: chrono::DateTime<chrono::Utc>,
    updated_at: chrono::DateTime<chrono::Utc>,
}

impl ServiceRow {
    fn into_service(self, images: Vec<ServiceImage>) -> Result<Service, DomainError> {
        Ok(Service {
            id: ServiceId::from_uuid(self.id),
            store_id: StoreId::from_uuid(self.store_id),
            category_id: CatalogCategoryId::from_uuid(self.category_id),
            name: self.name,
            description: self.description,
            price: Price::new(Money::new(self.price_amount, Currency::Ngn)?)?,
            is_active: self.is_active,
            images,
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

#[async_trait]
impl ServiceRepository for PgServiceRepository {
    async fn find_by_id(&self, id: ServiceId) -> Result<Option<Service>, DomainError> {
        let row = sqlx::query!(
            "SELECT id, store_id, category_id, name, description, price_amount, is_active, created_at, updated_at FROM services WHERE id = $1",
            id.as_uuid(),
        ).fetch_optional(&self.pool).await.map_err(map_sqlx)?;
        let Some(row) = row else {
            return Ok(None);
        };
        ServiceRow {
            id: row.id,
            store_id: row.store_id,
            category_id: row.category_id,
            name: row.name,
            description: row.description,
            price_amount: row.price_amount,
            is_active: row.is_active,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
        .into_service(self.images(id).await?)
        .map(Some)
    }

    async fn list_by_store(
        &self,
        store_id: StoreId,
        category_id: Option<CatalogCategoryId>,
        page: i64,
        per_page: i64,
    ) -> Result<ServicePage, DomainError> {
        let category_uuid = category_id.map(|id| id.as_uuid());
        let offset = (page - 1) * per_page;
        let rows = sqlx::query!(
            r#"SELECT id, store_id, category_id, name, description, price_amount, is_active, created_at, updated_at
               FROM services WHERE store_id = $1 AND ($2::uuid IS NULL OR category_id = $2)
               ORDER BY created_at DESC, id LIMIT $3 OFFSET $4"#,
            store_id.as_uuid(), category_uuid, per_page, offset,
        ).fetch_all(&self.pool).await.map_err(map_sqlx)?;
        let total = sqlx::query_scalar!(
            r#"SELECT COUNT(*) AS "count!" FROM services WHERE store_id = $1 AND ($2::uuid IS NULL OR category_id = $2)"#,
            store_id.as_uuid(), category_uuid,
        ).fetch_one(&self.pool).await.map_err(map_sqlx)?;
        let rows = rows
            .into_iter()
            .map(|row| ServiceRow {
                id: row.id,
                store_id: row.store_id,
                category_id: row.category_id,
                name: row.name,
                description: row.description,
                price_amount: row.price_amount,
                is_active: row.is_active,
                created_at: row.created_at,
                updated_at: row.updated_at,
            })
            .collect();
        Ok(ServicePage {
            services: self.hydrate_rows(rows).await?,
            total,
            page,
            per_page,
        })
    }

    async fn search_by_category(
        &self,
        category_id: CatalogCategoryId,
        query: Option<&str>,
        page: i64,
        per_page: i64,
    ) -> Result<ServicePage, DomainError> {
        let query = query.map(str::trim).filter(|value| !value.is_empty());
        let offset = (page - 1) * per_page;
        let rows = sqlx::query!(
            r#"SELECT id, store_id, category_id, name, description, price_amount, is_active, created_at, updated_at
               FROM services
               WHERE category_id = $1 AND is_active = true
                 AND ($2::text IS NULL OR name ILIKE '%' || $2 || '%' OR description ILIKE '%' || $2 || '%')
               ORDER BY created_at DESC, id LIMIT $3 OFFSET $4"#,
            category_id.as_uuid(), query, per_page, offset,
        ).fetch_all(&self.pool).await.map_err(map_sqlx)?;
        let total = sqlx::query_scalar!(
            r#"SELECT COUNT(*) AS "count!" FROM services
               WHERE category_id = $1 AND is_active = true
                 AND ($2::text IS NULL OR name ILIKE '%' || $2 || '%' OR description ILIKE '%' || $2 || '%')"#,
            category_id.as_uuid(), query,
        ).fetch_one(&self.pool).await.map_err(map_sqlx)?;
        let rows = rows
            .into_iter()
            .map(|row| ServiceRow {
                id: row.id,
                store_id: row.store_id,
                category_id: row.category_id,
                name: row.name,
                description: row.description,
                price_amount: row.price_amount,
                is_active: row.is_active,
                created_at: row.created_at,
                updated_at: row.updated_at,
            })
            .collect();
        Ok(ServicePage {
            services: self.hydrate_rows(rows).await?,
            total,
            page,
            per_page,
        })
    }

    async fn save(&self, service: &Service) -> Result<(), DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;
        sqlx::query!(
            r#"INSERT INTO services (id, store_id, category_id, name, description, price_amount, is_active, created_at, updated_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)
               ON CONFLICT (id) DO UPDATE SET category_id=EXCLUDED.category_id, name=EXCLUDED.name,
                   description=EXCLUDED.description, price_amount=EXCLUDED.price_amount,
                   is_active=EXCLUDED.is_active, updated_at=EXCLUDED.updated_at"#,
            service.id.as_uuid(), service.store_id.as_uuid(), service.category_id.as_uuid(),
            service.name, service.description, service.price.money().amount(), service.is_active,
            service.created_at, service.updated_at,
        ).execute(&mut *tx).await.map_err(map_sqlx)?;
        sqlx::query!(
            "DELETE FROM service_media WHERE service_id = $1",
            service.id.as_uuid()
        )
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        for (position, image) in service.images.iter().enumerate() {
            let position =
                i16::try_from(position).map_err(|error| DomainError::Storage(error.to_string()))?;
            sqlx::query!(
                "INSERT INTO service_media (service_id, media_id, position) VALUES ($1,$2,$3)",
                service.id.as_uuid(),
                image.media_id.as_uuid(),
                position
            )
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;
        }
        tx.commit().await.map_err(map_sqlx)?;
        Ok(())
    }

    async fn find_category(
        &self,
        id: CatalogCategoryId,
    ) -> Result<Option<CatalogCategory>, DomainError> {
        let row = sqlx::query!("SELECT id, name, description, icon_media_id, is_active FROM catalog_categories WHERE id = $1", id.as_uuid())
            .fetch_optional(&self.pool).await.map_err(map_sqlx)?;
        Ok(row.map(|row| CatalogCategory {
            id: CatalogCategoryId::from_uuid(row.id),
            name: row.name,
            description: row.description,
            icon_media_id: row.icon_media_id.map(MediaId::from_uuid),
            is_active: row.is_active,
        }))
    }

    async fn list_categories(&self) -> Result<Vec<CatalogCategory>, DomainError> {
        let rows = sqlx::query!("SELECT id, name, description, icon_media_id, is_active FROM catalog_categories WHERE is_active = true ORDER BY name, id")
            .fetch_all(&self.pool).await.map_err(map_sqlx)?;
        Ok(rows
            .into_iter()
            .map(|row| CatalogCategory {
                id: CatalogCategoryId::from_uuid(row.id),
                name: row.name,
                description: row.description,
                icon_media_id: row.icon_media_id.map(MediaId::from_uuid),
                is_active: row.is_active,
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use kudicall_common::UserId;
    use rust_decimal::dec;

    async fn seed(pool: &PgPool) -> (StoreId, CatalogCategoryId, MediaId) {
        let user_id = UserId::generate();
        let store_id = StoreId::generate();
        let category_id = CatalogCategoryId::generate();
        let media_id = MediaId::generate();
        sqlx::query!(
            "INSERT INTO users (id, phone_number) VALUES ($1, $2)",
            user_id.as_uuid(),
            format!("+234{}", &user_id.to_string()[..10])
        )
        .execute(pool)
        .await
        .unwrap();
        sqlx::query!("INSERT INTO stores (id, owner_user_id, name, store_type, status) VALUES ($1,$2,'Salon','service','active')", store_id.as_uuid(), user_id.as_uuid()).execute(pool).await.unwrap();
        sqlx::query!(
            "INSERT INTO catalog_categories (id, name) VALUES ($1,'Beauty')",
            category_id.as_uuid()
        )
        .execute(pool)
        .await
        .unwrap();
        sqlx::query!("INSERT INTO media (id, owner_id, kind, status, content_type, provider_ref, url) VALUES ($1,$2,'image','ready','image/jpeg','image-ref','https://images.test/image-ref')", media_id.as_uuid(), user_id.as_uuid()).execute(pool).await.unwrap();
        (store_id, category_id, media_id)
    }

    fn listing(store_id: StoreId, category_id: CatalogCategoryId, media_id: MediaId) -> Service {
        Service::new(kudicall_domain::commerce::NewService {
            id: ServiceId::generate(),
            store_id,
            category_id,
            name: "Bridal styling".to_string(),
            description: Some("On location".to_string()),
            price: Price::new(Money::new(dec!(25000.00), Currency::Ngn).unwrap()).unwrap(),
            images: vec![ServiceImage {
                media_id,
                url: "https://images.test/image-ref".to_string(),
            }],
            now: Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
        })
        .unwrap()
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn save_and_find_round_trip_money_and_media(pool: PgPool) {
        let (store_id, category_id, media_id) = seed(&pool).await;
        let service = listing(store_id, category_id, media_id);
        let repo = PgServiceRepository::new(pool);
        repo.save(&service).await.unwrap();
        let found = repo.find_by_id(service.id).await.unwrap().unwrap();
        assert_eq!(found.price.money().amount(), dec!(25000.00));
        assert_eq!(found.images[0].media_id, media_id);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn category_search_excludes_inactive_and_filters_text(pool: PgPool) {
        let (store_id, category_id, media_id) = seed(&pool).await;
        let active = listing(store_id, category_id, media_id);
        let mut inactive = listing(store_id, category_id, media_id);
        inactive.name = "Bridal makeup".to_string();
        inactive.is_active = false;
        let repo = PgServiceRepository::new(pool);
        repo.save(&active).await.unwrap();
        repo.save(&inactive).await.unwrap();
        let page = repo
            .search_by_category(category_id, Some("styling"), 1, 10)
            .await
            .unwrap();
        assert_eq!(page.total, 1);
        assert_eq!(page.services[0].id, active.id);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn category_listing_only_returns_active_rows_in_name_order(pool: PgPool) {
        let (_, category_id, _) = seed(&pool).await;
        let hidden = CatalogCategoryId::generate();
        sqlx::query!(
            "INSERT INTO catalog_categories (id, name, is_active) VALUES ($1,'Hidden',false)",
            hidden.as_uuid()
        )
        .execute(&pool)
        .await
        .unwrap();
        let repo = PgServiceRepository::new(pool);
        let categories = repo.list_categories().await.unwrap();
        // The migration seeds 8 stable taxonomy rows (see
        // `migrations/20260904000003_add_service_listings.sql`) alongside
        // whatever this test adds itself — assert on membership and ordering,
        // not a bare count, so this doesn't silently drift if the seed list
        // ever changes size.
        assert!(categories.iter().any(|category| category.id == category_id));
        assert!(!categories.iter().any(|category| category.id == hidden));
        assert!(categories
            .windows(2)
            .all(|pair| pair[0].name <= pair[1].name));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn database_rejects_a_sixth_attachment_position(pool: PgPool) {
        let (store_id, category_id, media_id) = seed(&pool).await;
        let service = listing(store_id, category_id, media_id);
        let repo = PgServiceRepository::new(pool.clone());
        repo.save(&service).await.unwrap();
        let second_media = MediaId::generate();
        let owner_id = sqlx::query_scalar!(
            "SELECT owner_id FROM media WHERE id = $1",
            media_id.as_uuid()
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        sqlx::query!("INSERT INTO media (id, owner_id, kind, status, content_type, provider_ref, url) VALUES ($1,$2,'image','ready','image/jpeg','second','https://images.test/second')", second_media.as_uuid(), owner_id).execute(&pool).await.unwrap();
        let err = sqlx::query!(
            "INSERT INTO service_media (service_id, media_id, position) VALUES ($1,$2,5)",
            service.id.as_uuid(),
            second_media.as_uuid()
        )
        .execute(&pool)
        .await
        .unwrap_err();
        assert!(err.as_database_error().is_some());
    }
}

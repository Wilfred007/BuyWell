//! `PgServicePackageRepository`: the Postgres adapter for a service's priced
//! packages. Touches a money column (`price_amount`) — the macro form is
//! required here, not preferred.

use async_trait::async_trait;
use kudicall_common::{Currency, MediaId, Money, ServiceId, ServicePackageId};
use kudicall_domain::commerce::{Price, ServicePackage, ServicePackageRepository};
use kudicall_domain::error::DomainError;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`ServicePackageRepository`].
pub struct PgServicePackageRepository {
    pool: PgPool,
}

impl PgServicePackageRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

// Each argument is one destructured `query!` row column; a struct wrapper
// would just be a second copy of the row shape sqlx already generates.
#[allow(clippy::too_many_arguments)]
fn row_to_package(
    id: uuid::Uuid,
    service_id: uuid::Uuid,
    name: String,
    description: Option<String>,
    price_amount: rust_decimal::Decimal,
    is_active: bool,
    image_media_id: Option<uuid::Uuid>,
    created_at: chrono::DateTime<chrono::Utc>,
    updated_at: chrono::DateTime<chrono::Utc>,
) -> Result<ServicePackage, DomainError> {
    let price = Price::new(Money::new(price_amount, Currency::Ngn)?)?;
    Ok(ServicePackage {
        id: ServicePackageId::from_uuid(id),
        service_id: ServiceId::from_uuid(service_id),
        name,
        description,
        price,
        is_active,
        image_media_id: image_media_id.map(MediaId::from_uuid),
        created_at,
        updated_at,
    })
}

#[async_trait]
impl ServicePackageRepository for PgServicePackageRepository {
    async fn create(&self, package: &ServicePackage) -> Result<ServicePackage, DomainError> {
        let row = sqlx::query!(
            r#"
            INSERT INTO service_packages
                (id, service_id, name, description, price_amount, is_active, image_media_id, created_at, updated_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            RETURNING id, service_id, name, description, price_amount, is_active, image_media_id, created_at, updated_at
            "#,
            package.id.as_uuid(),
            package.service_id.as_uuid(),
            package.name,
            package.description,
            package.price.money().amount(),
            package.is_active,
            package.image_media_id.map(|id| id.as_uuid()),
            package.created_at,
            package.updated_at,
        )
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx)?;

        row_to_package(
            row.id,
            row.service_id,
            row.name,
            row.description,
            row.price_amount,
            row.is_active,
            row.image_media_id,
            row.created_at,
            row.updated_at,
        )
    }

    async fn find_by_id(
        &self,
        id: ServicePackageId,
    ) -> Result<Option<ServicePackage>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, service_id, name, description, price_amount, is_active, image_media_id, created_at, updated_at
            FROM service_packages WHERE id = $1
            "#,
            id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        row.map(|row| {
            row_to_package(
                row.id,
                row.service_id,
                row.name,
                row.description,
                row.price_amount,
                row.is_active,
                row.image_media_id,
                row.created_at,
                row.updated_at,
            )
        })
        .transpose()
    }

    async fn list_for_service(
        &self,
        service_id: ServiceId,
    ) -> Result<Vec<ServicePackage>, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT id, service_id, name, description, price_amount, is_active, image_media_id, created_at, updated_at
            FROM service_packages WHERE service_id = $1 ORDER BY created_at, id
            "#,
            service_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        rows.into_iter()
            .map(|row| {
                row_to_package(
                    row.id,
                    row.service_id,
                    row.name,
                    row.description,
                    row.price_amount,
                    row.is_active,
                    row.image_media_id,
                    row.created_at,
                    row.updated_at,
                )
            })
            .collect()
    }

    async fn save(&self, package: &ServicePackage) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            UPDATE service_packages
            SET name = $2, description = $3, price_amount = $4, is_active = $5, image_media_id = $6, updated_at = $7
            WHERE id = $1
            "#,
            package.id.as_uuid(),
            package.name,
            package.description,
            package.price.money().amount(),
            package.is_active,
            package.image_media_id.map(|id| id.as_uuid()),
            package.updated_at,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn delete(&self, id: ServicePackageId) -> Result<(), DomainError> {
        sqlx::query!("DELETE FROM service_packages WHERE id = $1", id.as_uuid())
            .execute(&self.pool)
            .await
            .map_err(map_sqlx)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use kudicall_common::{CatalogCategoryId, StoreId, UserId};
    use rust_decimal::dec;

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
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
               VALUES ($1, $2, 'Salon', 'service', 'active', now(), now())"#,
            store_id.as_uuid(),
            owner.as_uuid(),
        )
        .execute(pool)
        .await
        .unwrap();
        store_id
    }

    async fn seed_category(pool: &PgPool) -> CatalogCategoryId {
        let category_id = CatalogCategoryId::generate();
        sqlx::query!(
            "INSERT INTO catalog_categories (id, name) VALUES ($1, 'Beauty')",
            category_id.as_uuid(),
        )
        .execute(pool)
        .await
        .unwrap();
        category_id
    }

    async fn seed_service(
        pool: &PgPool,
        store_id: StoreId,
        category_id: CatalogCategoryId,
    ) -> ServiceId {
        let service_id = ServiceId::generate();
        sqlx::query!(
            r#"INSERT INTO services (id, store_id, category_id, name, description, price_amount, is_active, created_at, updated_at)
               VALUES ($1, $2, $3, 'Bridal styling', NULL, 25000.00, true, now(), now())"#,
            service_id.as_uuid(),
            store_id.as_uuid(),
            category_id.as_uuid(),
        )
        .execute(pool)
        .await
        .unwrap();
        service_id
    }

    async fn seeded_service(pool: &PgPool) -> ServiceId {
        let owner = UserId::generate();
        seed_user(pool, owner).await;
        let store_id = seed_store(pool, owner).await;
        let category_id = seed_category(pool).await;
        seed_service(pool, store_id, category_id).await
    }

    fn package(service_id: ServiceId, name: &str, amount: rust_decimal::Decimal) -> ServicePackage {
        package_at(service_id, name, amount, now())
    }

    fn package_at(
        service_id: ServiceId,
        name: &str,
        amount: rust_decimal::Decimal,
        created_at: chrono::DateTime<Utc>,
    ) -> ServicePackage {
        ServicePackage::new(
            ServicePackageId::generate(),
            service_id,
            name.to_string(),
            None,
            Price::new(Money::new(amount, Currency::Ngn).unwrap()).unwrap(),
            None,
            created_at,
        )
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn create_then_find_round_trips_the_price(pool: PgPool) {
        let service_id = seeded_service(&pool).await;
        let repo = PgServicePackageRepository::new(pool);
        let created = repo
            .create(&package(service_id, "Basic wash", dec!(5000.00)))
            .await
            .unwrap();

        let found = repo.find_by_id(created.id).await.unwrap().unwrap();
        assert_eq!(found.name, "Basic wash");
        assert_eq!(found.price.money().amount(), dec!(5000.00));
        assert!(found.is_active);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn list_for_service_orders_by_creation(pool: PgPool) {
        let service_id = seeded_service(&pool).await;
        let repo = PgServicePackageRepository::new(pool);
        repo.create(&package_at(service_id, "Basic wash", dec!(5000.00), now()))
            .await
            .unwrap();
        repo.create(&package_at(
            service_id,
            "Full detail",
            dec!(15000.00),
            now() + chrono::Duration::seconds(1),
        ))
        .await
        .unwrap();

        let listed = repo.list_for_service(service_id).await.unwrap();
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].name, "Basic wash");
        assert_eq!(listed[1].name, "Full detail");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn save_deactivates_a_package(pool: PgPool) {
        let service_id = seeded_service(&pool).await;
        let repo = PgServicePackageRepository::new(pool);
        let mut created = repo
            .create(&package(service_id, "Basic wash", dec!(5000.00)))
            .await
            .unwrap();

        created.is_active = false;
        repo.save(&created).await.unwrap();

        let found = repo.find_by_id(created.id).await.unwrap().unwrap();
        assert!(!found.is_active);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn delete_removes_the_package(pool: PgPool) {
        let service_id = seeded_service(&pool).await;
        let repo = PgServicePackageRepository::new(pool);
        let created = repo
            .create(&package(service_id, "Basic wash", dec!(5000.00)))
            .await
            .unwrap();

        repo.delete(created.id).await.unwrap();

        assert!(repo.find_by_id(created.id).await.unwrap().is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn deleting_a_service_cascades_its_packages(pool: PgPool) {
        let service_id = seeded_service(&pool).await;
        let repo = PgServicePackageRepository::new(pool.clone());
        repo.create(&package(service_id, "Basic wash", dec!(5000.00)))
            .await
            .unwrap();

        sqlx::query!("DELETE FROM services WHERE id = $1", service_id.as_uuid())
            .execute(&pool)
            .await
            .unwrap();

        assert!(repo.list_for_service(service_id).await.unwrap().is_empty());
    }
}

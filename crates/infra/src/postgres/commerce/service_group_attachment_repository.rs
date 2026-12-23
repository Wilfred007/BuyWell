//! `PgServiceGroupAttachmentRepository`: the Postgres adapter for a
//! service's complimentary and extras group attachments. Mirrors
//! [`PgProductGroupAttachmentRepository`](super::PgProductGroupAttachmentRepository).

use async_trait::async_trait;
use kudicall_common::{ProductGroupId, ServiceId};
use kudicall_domain::commerce::{
    ServiceComplimentaryGroup, ServiceExtrasGroup, ServiceGroupAttachmentRepository,
};
use kudicall_domain::error::DomainError;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`ServiceGroupAttachmentRepository`].
pub struct PgServiceGroupAttachmentRepository {
    pool: PgPool,
}

impl PgServiceGroupAttachmentRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn row_to_complimentary(
    service_id: uuid::Uuid,
    group_id: uuid::Uuid,
    min_selections: i32,
    max_selections: i32,
    created_at: chrono::DateTime<chrono::Utc>,
) -> ServiceComplimentaryGroup {
    ServiceComplimentaryGroup {
        service_id: ServiceId::from_uuid(service_id),
        group_id: ProductGroupId::from_uuid(group_id),
        min_selections: min_selections as u32,
        max_selections: max_selections as u32,
        created_at,
    }
}

fn row_to_extras(
    service_id: uuid::Uuid,
    group_id: uuid::Uuid,
    created_at: chrono::DateTime<chrono::Utc>,
) -> ServiceExtrasGroup {
    ServiceExtrasGroup {
        service_id: ServiceId::from_uuid(service_id),
        group_id: ProductGroupId::from_uuid(group_id),
        created_at,
    }
}

#[async_trait]
impl ServiceGroupAttachmentRepository for PgServiceGroupAttachmentRepository {
    async fn attach_complimentary(
        &self,
        attachment: &ServiceComplimentaryGroup,
    ) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO service_complimentary_groups (service_id, group_id, min_selections, max_selections, created_at)
            VALUES ($1, $2, $3, $4, $5)
            ON CONFLICT (service_id, group_id) DO UPDATE SET
                min_selections = EXCLUDED.min_selections,
                max_selections = EXCLUDED.max_selections
            "#,
            attachment.service_id.as_uuid(),
            attachment.group_id.as_uuid(),
            attachment.min_selections as i32,
            attachment.max_selections as i32,
            attachment.created_at,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn detach_complimentary(
        &self,
        service_id: ServiceId,
        group_id: ProductGroupId,
    ) -> Result<(), DomainError> {
        sqlx::query!(
            "DELETE FROM service_complimentary_groups WHERE service_id = $1 AND group_id = $2",
            service_id.as_uuid(),
            group_id.as_uuid(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn list_complimentary_for_service(
        &self,
        service_id: ServiceId,
    ) -> Result<Vec<ServiceComplimentaryGroup>, DomainError> {
        let rows = sqlx::query!(
            "SELECT service_id, group_id, min_selections, max_selections, created_at
             FROM service_complimentary_groups WHERE service_id = $1 ORDER BY group_id",
            service_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(rows
            .into_iter()
            .map(|row| {
                row_to_complimentary(
                    row.service_id,
                    row.group_id,
                    row.min_selections,
                    row.max_selections,
                    row.created_at,
                )
            })
            .collect())
    }

    async fn attach_extras(
        &self,
        service_id: ServiceId,
        group_id: ProductGroupId,
    ) -> Result<(), DomainError> {
        sqlx::query!(
            "INSERT INTO service_extras_groups (service_id, group_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
            service_id.as_uuid(),
            group_id.as_uuid(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn detach_extras(
        &self,
        service_id: ServiceId,
        group_id: ProductGroupId,
    ) -> Result<(), DomainError> {
        sqlx::query!(
            "DELETE FROM service_extras_groups WHERE service_id = $1 AND group_id = $2",
            service_id.as_uuid(),
            group_id.as_uuid(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn list_extras_for_service(
        &self,
        service_id: ServiceId,
    ) -> Result<Vec<ServiceExtrasGroup>, DomainError> {
        let rows = sqlx::query!(
            "SELECT service_id, group_id, created_at FROM service_extras_groups WHERE service_id = $1 ORDER BY group_id",
            service_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(rows
            .into_iter()
            .map(|row| row_to_extras(row.service_id, row.group_id, row.created_at))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use kudicall_common::{CatalogCategoryId, ProductGroupId as PGroupId, StoreId, UserId};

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

    async fn seed_product_group(pool: &PgPool, store_id: StoreId) -> PGroupId {
        let group_id = PGroupId::generate();
        sqlx::query!(
            "INSERT INTO product_groups (id, store_id, name, created_at, updated_at) VALUES ($1, $2, 'Add-ons', now(), now())",
            group_id.as_uuid(),
            store_id.as_uuid(),
        )
        .execute(pool)
        .await
        .unwrap();
        group_id
    }

    async fn seeded(pool: &PgPool) -> (ServiceId, PGroupId) {
        let owner = UserId::generate();
        seed_user(pool, owner).await;
        let store_id = seed_store(pool, owner).await;
        let category_id = seed_category(pool).await;
        let service_id = seed_service(pool, store_id, category_id).await;
        let group_id = seed_product_group(pool, store_id).await;
        (service_id, group_id)
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn attach_then_list_round_trips_complimentary(pool: PgPool) {
        let (service_id, group_id) = seeded(&pool).await;
        let repo = PgServiceGroupAttachmentRepository::new(pool);
        let attachment = ServiceComplimentaryGroup::new(service_id, group_id, 1, 2, now()).unwrap();
        repo.attach_complimentary(&attachment).await.unwrap();

        let listed = repo
            .list_complimentary_for_service(service_id)
            .await
            .unwrap();
        assert_eq!(listed, vec![attachment]);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn re_attaching_complimentary_overwrites_the_range(pool: PgPool) {
        let (service_id, group_id) = seeded(&pool).await;
        let repo = PgServiceGroupAttachmentRepository::new(pool);
        repo.attach_complimentary(
            &ServiceComplimentaryGroup::new(service_id, group_id, 1, 1, now()).unwrap(),
        )
        .await
        .unwrap();
        repo.attach_complimentary(
            &ServiceComplimentaryGroup::new(service_id, group_id, 2, 3, now()).unwrap(),
        )
        .await
        .unwrap();

        let listed = repo
            .list_complimentary_for_service(service_id)
            .await
            .unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].min_selections, 2);
        assert_eq!(listed[0].max_selections, 3);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn attach_then_list_round_trips_extras(pool: PgPool) {
        let (service_id, group_id) = seeded(&pool).await;
        let repo = PgServiceGroupAttachmentRepository::new(pool);
        repo.attach_extras(service_id, group_id).await.unwrap();

        let listed = repo.list_extras_for_service(service_id).await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].service_id, service_id);
        assert_eq!(listed[0].group_id, group_id);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn attaching_extras_twice_is_a_no_op(pool: PgPool) {
        let (service_id, group_id) = seeded(&pool).await;
        let repo = PgServiceGroupAttachmentRepository::new(pool);
        repo.attach_extras(service_id, group_id).await.unwrap();
        repo.attach_extras(service_id, group_id).await.unwrap();

        assert_eq!(
            repo.list_extras_for_service(service_id)
                .await
                .unwrap()
                .len(),
            1
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn detaching_is_idempotent(pool: PgPool) {
        let (service_id, group_id) = seeded(&pool).await;
        let repo = PgServiceGroupAttachmentRepository::new(pool);
        repo.detach_complimentary(service_id, group_id)
            .await
            .unwrap();
        repo.detach_complimentary(service_id, group_id)
            .await
            .unwrap();
        repo.detach_extras(service_id, group_id).await.unwrap();
        repo.detach_extras(service_id, group_id).await.unwrap();
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn deleting_a_service_cascades_its_attachments(pool: PgPool) {
        let (service_id, group_id) = seeded(&pool).await;
        let repo = PgServiceGroupAttachmentRepository::new(pool.clone());
        repo.attach_complimentary(
            &ServiceComplimentaryGroup::new(service_id, group_id, 1, 1, now()).unwrap(),
        )
        .await
        .unwrap();
        repo.attach_extras(service_id, group_id).await.unwrap();

        sqlx::query!("DELETE FROM services WHERE id = $1", service_id.as_uuid())
            .execute(&pool)
            .await
            .unwrap();

        assert!(repo
            .list_complimentary_for_service(service_id)
            .await
            .unwrap()
            .is_empty());
        assert!(repo
            .list_extras_for_service(service_id)
            .await
            .unwrap()
            .is_empty());
    }
}

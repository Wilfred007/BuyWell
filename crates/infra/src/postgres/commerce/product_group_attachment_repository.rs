//! `PgProductGroupAttachmentRepository`: the Postgres adapter for product
//! complimentary and extras group attachments.

use async_trait::async_trait;
use kudicall_common::{ProductGroupId, ProductId};
use kudicall_domain::commerce::{
    ProductComplimentaryGroup, ProductExtrasGroup, ProductGroupAttachmentRepository,
};
use kudicall_domain::error::DomainError;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`ProductGroupAttachmentRepository`].
pub struct PgProductGroupAttachmentRepository {
    pool: PgPool,
}

impl PgProductGroupAttachmentRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn selection_to_i32(value: u32) -> Result<i32, DomainError> {
    i32::try_from(value)
        .map_err(|error| DomainError::Storage(format!("selection count exceeds INTEGER: {error}")))
}

fn selection_from_i32(value: i32) -> Result<u32, DomainError> {
    u32::try_from(value)
        .map_err(|error| DomainError::Storage(format!("negative selection count: {error}")))
}

fn row_to_complimentary(
    product_id: uuid::Uuid,
    group_id: uuid::Uuid,
    min_selections: i32,
    max_selections: i32,
    created_at: chrono::DateTime<chrono::Utc>,
) -> Result<ProductComplimentaryGroup, DomainError> {
    ProductComplimentaryGroup::new(
        ProductId::from_uuid(product_id),
        ProductGroupId::from_uuid(group_id),
        selection_from_i32(min_selections)?,
        selection_from_i32(max_selections)?,
        created_at,
    )
}

fn row_to_extras(
    product_id: uuid::Uuid,
    group_id: uuid::Uuid,
    created_at: chrono::DateTime<chrono::Utc>,
) -> ProductExtrasGroup {
    ProductExtrasGroup::new(
        ProductId::from_uuid(product_id),
        ProductGroupId::from_uuid(group_id),
        created_at,
    )
}

#[async_trait]
impl ProductGroupAttachmentRepository for PgProductGroupAttachmentRepository {
    async fn attach_complimentary(
        &self,
        attachment: &ProductComplimentaryGroup,
    ) -> Result<(), DomainError> {
        let min_selections = selection_to_i32(attachment.min_selections)?;
        let max_selections = selection_to_i32(attachment.max_selections)?;
        sqlx::query!(
            r#"
            INSERT INTO product_complimentary_groups
                (product_id, group_id, min_selections, max_selections, created_at)
            VALUES ($1, $2, $3, $4, $5)
            ON CONFLICT (product_id, group_id) DO UPDATE SET
                min_selections = EXCLUDED.min_selections,
                max_selections = EXCLUDED.max_selections
            "#,
            attachment.product_id.as_uuid(),
            attachment.group_id.as_uuid(),
            min_selections,
            max_selections,
            attachment.created_at,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn detach_complimentary(
        &self,
        product_id: ProductId,
        group_id: ProductGroupId,
    ) -> Result<(), DomainError> {
        sqlx::query!(
            "DELETE FROM product_complimentary_groups WHERE product_id = $1 AND group_id = $2",
            product_id.as_uuid(),
            group_id.as_uuid(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn list_complimentary_for_product(
        &self,
        product_id: ProductId,
    ) -> Result<Vec<ProductComplimentaryGroup>, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT product_id, group_id, min_selections, max_selections, created_at
            FROM product_complimentary_groups
            WHERE product_id = $1
            ORDER BY group_id
            "#,
            product_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        rows.into_iter()
            .map(|row| {
                row_to_complimentary(
                    row.product_id,
                    row.group_id,
                    row.min_selections,
                    row.max_selections,
                    row.created_at,
                )
            })
            .collect()
    }

    async fn attach_extras(
        &self,
        product_id: ProductId,
        group_id: ProductGroupId,
    ) -> Result<(), DomainError> {
        sqlx::query!(
            "INSERT INTO product_extras_groups (product_id, group_id) VALUES ($1, $2) ON CONFLICT DO NOTHING",
            product_id.as_uuid(),
            group_id.as_uuid(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn detach_extras(
        &self,
        product_id: ProductId,
        group_id: ProductGroupId,
    ) -> Result<(), DomainError> {
        sqlx::query!(
            "DELETE FROM product_extras_groups WHERE product_id = $1 AND group_id = $2",
            product_id.as_uuid(),
            group_id.as_uuid(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn list_extras_for_product(
        &self,
        product_id: ProductId,
    ) -> Result<Vec<ProductExtrasGroup>, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT product_id, group_id, created_at
            FROM product_extras_groups
            WHERE product_id = $1
            ORDER BY group_id
            "#,
            product_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(rows
            .into_iter()
            .map(|row| row_to_extras(row.product_id, row.group_id, row.created_at))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use kudicall_common::{Currency, Money, StoreId, UserId};
    use kudicall_domain::commerce::{Price, Product};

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
               VALUES ($1, $2, 'store', 'product', 'active', now(), now())"#,
            store_id.as_uuid(),
            owner.as_uuid(),
        )
        .execute(pool)
        .await
        .unwrap();
        store_id
    }

    async fn seed_product(pool: &PgPool, store_id: StoreId) -> ProductId {
        let product = Product::new(
            ProductId::generate(),
            store_id,
            "Jollof rice".to_string(),
            None,
            Price::new(Money::new(2500.into(), Currency::Ngn).unwrap()).unwrap(),
            now(),
        );
        sqlx::query!(
            r#"INSERT INTO products (id, store_id, name, description, price_amount, is_active, created_at, updated_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7,$8)"#,
            product.id.as_uuid(),
            product.store_id.as_uuid(),
            product.name,
            product.description,
            product.price.money().amount(),
            product.is_active,
            product.created_at,
            product.updated_at,
        )
        .execute(pool)
        .await
        .unwrap();
        product.id
    }

    async fn seed_product_group(pool: &PgPool, store_id: StoreId) -> ProductGroupId {
        let group_id = ProductGroupId::generate();
        sqlx::query!(
            r#"INSERT INTO product_groups (id, store_id, name, created_at, updated_at)
               VALUES ($1, $2, 'Sides', now(), now())"#,
            group_id.as_uuid(),
            store_id.as_uuid(),
        )
        .execute(pool)
        .await
        .unwrap();
        group_id
    }

    async fn seed_product_and_group(pool: &PgPool) -> (ProductId, ProductGroupId) {
        let owner = UserId::generate();
        seed_user(pool, owner).await;
        let store_id = seed_store(pool, owner).await;
        let product_id = seed_product(pool, store_id).await;
        let group_id = seed_product_group(pool, store_id).await;
        (product_id, group_id)
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn attach_then_list_round_trips_complimentary(pool: PgPool) {
        let (product_id, group_id) = seed_product_and_group(&pool).await;
        let attachment = ProductComplimentaryGroup::new(product_id, group_id, 1, 2, now()).unwrap();
        let repo = PgProductGroupAttachmentRepository::new(pool);

        repo.attach_complimentary(&attachment).await.unwrap();

        let found = repo
            .list_complimentary_for_product(product_id)
            .await
            .unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].product_id, product_id);
        assert_eq!(found[0].group_id, group_id);
        assert_eq!(found[0].min_selections, 1);
        assert_eq!(found[0].max_selections, 2);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn attach_then_list_round_trips_extras(pool: PgPool) {
        let (product_id, group_id) = seed_product_and_group(&pool).await;
        let repo = PgProductGroupAttachmentRepository::new(pool);

        repo.attach_extras(product_id, group_id).await.unwrap();

        let found = repo.list_extras_for_product(product_id).await.unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].product_id, product_id);
        assert_eq!(found[0].group_id, group_id);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn reattaching_complimentary_overwrites_the_selection_range(pool: PgPool) {
        let (product_id, group_id) = seed_product_and_group(&pool).await;
        let first = ProductComplimentaryGroup::new(product_id, group_id, 1, 2, now()).unwrap();
        let replacement =
            ProductComplimentaryGroup::new(product_id, group_id, 2, 4, now()).unwrap();
        let repo = PgProductGroupAttachmentRepository::new(pool);

        repo.attach_complimentary(&first).await.unwrap();
        repo.attach_complimentary(&replacement).await.unwrap();

        let found = repo
            .list_complimentary_for_product(product_id)
            .await
            .unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].min_selections, 2);
        assert_eq!(found[0].max_selections, 4);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn detach_is_idempotent_for_complimentary_and_extras(pool: PgPool) {
        let (product_id, group_id) = seed_product_and_group(&pool).await;
        let complimentary =
            ProductComplimentaryGroup::new(product_id, group_id, 1, 2, now()).unwrap();
        let repo = PgProductGroupAttachmentRepository::new(pool);
        repo.attach_complimentary(&complimentary).await.unwrap();
        repo.attach_extras(product_id, group_id).await.unwrap();

        repo.detach_complimentary(product_id, group_id)
            .await
            .unwrap();
        repo.detach_complimentary(product_id, group_id)
            .await
            .unwrap();
        repo.detach_extras(product_id, group_id).await.unwrap();
        repo.detach_extras(product_id, group_id).await.unwrap();

        assert!(repo
            .list_complimentary_for_product(product_id)
            .await
            .unwrap()
            .is_empty());
        assert!(repo
            .list_extras_for_product(product_id)
            .await
            .unwrap()
            .is_empty());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn deleting_product_cascades_both_attachment_kinds(pool: PgPool) {
        let (product_id, group_id) = seed_product_and_group(&pool).await;
        let complimentary =
            ProductComplimentaryGroup::new(product_id, group_id, 1, 2, now()).unwrap();
        let repo = PgProductGroupAttachmentRepository::new(pool.clone());
        repo.attach_complimentary(&complimentary).await.unwrap();
        repo.attach_extras(product_id, group_id).await.unwrap();

        sqlx::query!("DELETE FROM products WHERE id = $1", product_id.as_uuid())
            .execute(&pool)
            .await
            .unwrap();

        assert!(repo
            .list_complimentary_for_product(product_id)
            .await
            .unwrap()
            .is_empty());
        assert!(repo
            .list_extras_for_product(product_id)
            .await
            .unwrap()
            .is_empty());
    }
}

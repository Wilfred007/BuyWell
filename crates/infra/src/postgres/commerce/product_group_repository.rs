//! `PgProductGroupRepository`: the Postgres adapter for store-scoped product
//! group lookups, persistence, and membership.

use async_trait::async_trait;
use kudicall_common::{ProductGroupId, ProductId, StoreId};
use kudicall_domain::commerce::{ProductGroup, ProductGroupRepository};
use kudicall_domain::error::DomainError;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`ProductGroupRepository`].
pub struct PgProductGroupRepository {
    pool: PgPool,
}

impl PgProductGroupRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn row_to_group(
    id: uuid::Uuid,
    store_id: uuid::Uuid,
    name: String,
    created_at: chrono::DateTime<chrono::Utc>,
    updated_at: chrono::DateTime<chrono::Utc>,
) -> ProductGroup {
    ProductGroup {
        id: ProductGroupId::from_uuid(id),
        store_id: StoreId::from_uuid(store_id),
        name,
        created_at,
        updated_at,
    }
}

#[async_trait]
impl ProductGroupRepository for PgProductGroupRepository {
    async fn find_by_id(&self, id: ProductGroupId) -> Result<Option<ProductGroup>, DomainError> {
        let row = sqlx::query!(
            "SELECT id, store_id, name, created_at, updated_at FROM product_groups WHERE id = $1",
            id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(row.map(|row| {
            row_to_group(
                row.id,
                row.store_id,
                row.name,
                row.created_at,
                row.updated_at,
            )
        }))
    }

    async fn list_by_store(&self, store_id: StoreId) -> Result<Vec<ProductGroup>, DomainError> {
        let rows = sqlx::query!(
            "SELECT id, store_id, name, created_at, updated_at FROM product_groups WHERE store_id = $1 ORDER BY name, id",
            store_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(rows
            .into_iter()
            .map(|row| {
                row_to_group(
                    row.id,
                    row.store_id,
                    row.name,
                    row.created_at,
                    row.updated_at,
                )
            })
            .collect())
    }

    async fn save(&self, group: &ProductGroup) -> Result<(), DomainError> {
        sqlx::query!(
            r#"INSERT INTO product_groups (id, store_id, name, created_at, updated_at)
               VALUES ($1,$2,$3,$4,$5)
               ON CONFLICT (id) DO UPDATE SET name = EXCLUDED.name, updated_at = EXCLUDED.updated_at"#,
            group.id.as_uuid(),
            group.store_id.as_uuid(),
            group.name,
            group.created_at,
            group.updated_at,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn delete(&self, id: ProductGroupId) -> Result<(), DomainError> {
        sqlx::query!("DELETE FROM product_groups WHERE id = $1", id.as_uuid())
            .execute(&self.pool)
            .await
            .map_err(map_sqlx)?;
        Ok(())
    }

    async fn list_members(&self, group_id: ProductGroupId) -> Result<Vec<ProductId>, DomainError> {
        let rows = sqlx::query!(
            "SELECT product_id FROM product_group_members WHERE group_id = $1",
            group_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(rows
            .into_iter()
            .map(|row| ProductId::from_uuid(row.product_id))
            .collect())
    }

    async fn add_member(
        &self,
        group_id: ProductGroupId,
        product_id: ProductId,
    ) -> Result<(), DomainError> {
        sqlx::query!(
            "INSERT INTO product_group_members (group_id, product_id) VALUES ($1,$2) ON CONFLICT DO NOTHING",
            group_id.as_uuid(),
            product_id.as_uuid(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn remove_member(
        &self,
        group_id: ProductGroupId,
        product_id: ProductId,
    ) -> Result<(), DomainError> {
        sqlx::query!(
            "DELETE FROM product_group_members WHERE group_id = $1 AND product_id = $2",
            group_id.as_uuid(),
            product_id.as_uuid(),
        )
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
    use kudicall_common::{Currency, Money, UserId};
    use kudicall_domain::commerce::{Price, Product};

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
            "Ankara fabric".to_string(),
            None,
            Price::new(Money::new(rust_decimal::Decimal::from(2500), Currency::Ngn).unwrap())
                .unwrap(),
            Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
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

    #[sqlx::test(migrations = "../../migrations")]
    async fn save_then_find_round_trips_the_name(pool: PgPool) {
        let owner = UserId::generate();
        seed_user(&pool, owner).await;
        let store_id = seed_store(&pool, owner).await;
        let group = ProductGroup::new(
            ProductGroupId::generate(),
            store_id,
            "Combo meals".to_string(),
            Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
        );
        let repo = PgProductGroupRepository::new(pool);
        repo.save(&group).await.unwrap();
        let found = repo.find_by_id(group.id).await.unwrap().unwrap();
        assert_eq!(found.name, "Combo meals");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn membership_add_remove_and_delete_cascade(pool: PgPool) {
        let owner = UserId::generate();
        seed_user(&pool, owner).await;
        let store_id = seed_store(&pool, owner).await;
        let product_id = seed_product(&pool, store_id).await;
        let group = ProductGroup::new(
            ProductGroupId::generate(),
            store_id,
            "Combo meals".to_string(),
            Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
        );
        let repo = PgProductGroupRepository::new(pool);
        repo.save(&group).await.unwrap();
        repo.add_member(group.id, product_id).await.unwrap();
        assert_eq!(repo.list_members(group.id).await.unwrap(), vec![product_id]);

        repo.remove_member(group.id, product_id).await.unwrap();
        assert!(repo.list_members(group.id).await.unwrap().is_empty());

        repo.add_member(group.id, product_id).await.unwrap();
        repo.delete(group.id).await.unwrap();
        assert!(repo.find_by_id(group.id).await.unwrap().is_none());
    }
}

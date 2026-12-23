//! `PgProductRepository`: the Postgres adapter for product lookups and
//! persistence. Touches a money column (`price_amount`) — the macro form is
//! required here, not preferred.

use async_trait::async_trait;
use kudicall_common::{Currency, Money, ProductId, StoreId};
use kudicall_domain::commerce::{Price, Product, ProductRepository};
use kudicall_domain::error::DomainError;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`ProductRepository`].
pub struct PgProductRepository {
    pool: PgPool,
}

impl PgProductRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

// Each argument is one destructured `query!` row column; a struct wrapper
// would just be a second copy of the row shape sqlx already generates.
#[allow(clippy::too_many_arguments)]
fn row_to_product(
    id: uuid::Uuid,
    store_id: uuid::Uuid,
    name: String,
    description: Option<String>,
    price_amount: rust_decimal::Decimal,
    is_active: bool,
    created_at: chrono::DateTime<chrono::Utc>,
    updated_at: chrono::DateTime<chrono::Utc>,
) -> Result<Product, DomainError> {
    let money = Money::new(price_amount, Currency::Ngn)?;
    let price = Price::new(money)?;
    Ok(Product {
        id: ProductId::from_uuid(id),
        store_id: StoreId::from_uuid(store_id),
        name,
        description,
        price,
        is_active,
        created_at,
        updated_at,
    })
}

#[async_trait]
impl ProductRepository for PgProductRepository {
    async fn find_by_id(&self, id: ProductId) -> Result<Option<Product>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, store_id, name, description, price_amount, is_active, created_at, updated_at
            FROM products
            WHERE id = $1
            "#,
            id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        row.map(|row| {
            row_to_product(
                row.id,
                row.store_id,
                row.name,
                row.description,
                row.price_amount,
                row.is_active,
                row.created_at,
                row.updated_at,
            )
        })
        .transpose()
    }

    async fn list_by_store(&self, store_id: StoreId) -> Result<Vec<Product>, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT id, store_id, name, description, price_amount, is_active, created_at, updated_at
            FROM products
            WHERE store_id = $1
            ORDER BY created_at
            "#,
            store_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        rows.into_iter()
            .map(|row| {
                row_to_product(
                    row.id,
                    row.store_id,
                    row.name,
                    row.description,
                    row.price_amount,
                    row.is_active,
                    row.created_at,
                    row.updated_at,
                )
            })
            .collect()
    }

    async fn save(&self, product: &Product) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO products (id, store_id, name, description, price_amount, is_active, created_at, updated_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            ON CONFLICT (id) DO UPDATE SET
                name = EXCLUDED.name,
                description = EXCLUDED.description,
                price_amount = EXCLUDED.price_amount,
                is_active = EXCLUDED.is_active,
                updated_at = EXCLUDED.updated_at
            "#,
            product.id.as_uuid(),
            product.store_id.as_uuid(),
            product.name,
            product.description,
            product.price.money().amount(),
            product.is_active,
            product.created_at,
            product.updated_at,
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
    use rust_decimal::dec;

    async fn seed_user(pool: &PgPool, id: kudicall_common::UserId) {
        sqlx::query!(
            "INSERT INTO users (id, phone_number) VALUES ($1, $2)",
            id.as_uuid(),
            format!("+234{}", &id.to_string()[..10]),
        )
        .execute(pool)
        .await
        .unwrap();
    }

    async fn seed_store(pool: &PgPool, owner: kudicall_common::UserId) -> StoreId {
        let store_id = StoreId::generate();
        sqlx::query!(
            r#"
            INSERT INTO stores (id, owner_user_id, name, store_type, status, created_at, updated_at)
            VALUES ($1, $2, 'store', 'product', 'active', now(), now())
            "#,
            store_id.as_uuid(),
            owner.as_uuid(),
        )
        .execute(pool)
        .await
        .unwrap();
        store_id
    }

    fn sample_product(store_id: StoreId, amount: rust_decimal::Decimal) -> Product {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        Product::new(
            ProductId::generate(),
            store_id,
            "Ankara fabric".to_string(),
            None,
            Price::new(Money::new(amount, Currency::Ngn).unwrap()).unwrap(),
            now,
        )
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn save_then_find_round_trips_the_price(pool: PgPool) {
        let owner = kudicall_common::UserId::generate();
        seed_user(&pool, owner).await;
        let store_id = seed_store(&pool, owner).await;
        let product = sample_product(store_id, dec!(2500.00));

        let repo = PgProductRepository::new(pool);
        repo.save(&product).await.unwrap();
        let found = repo.find_by_id(product.id).await.unwrap().unwrap();
        assert_eq!(found.price.money().amount(), dec!(2500.00));
        assert_eq!(found.price.money().currency(), Currency::Ngn);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn save_upserts_on_conflict(pool: PgPool) {
        let owner = kudicall_common::UserId::generate();
        seed_user(&pool, owner).await;
        let store_id = seed_store(&pool, owner).await;
        let mut product = sample_product(store_id, dec!(2500.00));

        let repo = PgProductRepository::new(pool);
        repo.save(&product).await.unwrap();
        product.is_active = false;
        product.price = Price::new(Money::new(dec!(3000.00), Currency::Ngn).unwrap()).unwrap();
        repo.save(&product).await.unwrap();

        let found = repo.find_by_id(product.id).await.unwrap().unwrap();
        assert!(!found.is_active);
        assert_eq!(found.price.money().amount(), dec!(3000.00));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn list_by_store_scopes_correctly(pool: PgPool) {
        let owner = kudicall_common::UserId::generate();
        seed_user(&pool, owner).await;
        let store_a = seed_store(&pool, owner).await;
        let store_b = seed_store(&pool, owner).await;
        let repo = PgProductRepository::new(pool);
        repo.save(&sample_product(store_a, dec!(1.00)))
            .await
            .unwrap();
        repo.save(&sample_product(store_b, dec!(2.00)))
            .await
            .unwrap();

        let found = repo.list_by_store(store_a).await.unwrap();
        assert_eq!(found.len(), 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn missing_product_is_none(pool: PgPool) {
        let repo = PgProductRepository::new(pool);
        assert!(repo
            .find_by_id(ProductId::generate())
            .await
            .unwrap()
            .is_none());
    }
}

//! `PgCartRepository`: the Postgres adapter for a buyer's cart.

use async_trait::async_trait;
use kudicall_common::{CartId, ProductId, UserId};
use kudicall_domain::commerce::{Cart, CartItem, CartRepository};
use kudicall_domain::error::DomainError;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`CartRepository`].
pub struct PgCartRepository {
    pool: PgPool,
}

impl PgCartRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl CartRepository for PgCartRepository {
    async fn find_by_buyer(&self, buyer: UserId) -> Result<Option<Cart>, DomainError> {
        let Some(cart_row) = sqlx::query!(
            r#"SELECT id, buyer_user_id FROM carts WHERE buyer_user_id = $1"#,
            buyer.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?
        else {
            return Ok(None);
        };

        let item_rows = sqlx::query!(
            r#"SELECT product_id, quantity FROM cart_items WHERE cart_id = $1"#,
            cart_row.id,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        let items = item_rows
            .into_iter()
            .map(|row| {
                Ok(CartItem {
                    product_id: ProductId::from_uuid(row.product_id),
                    quantity: u32::try_from(row.quantity).map_err(|_| {
                        DomainError::Storage("negative stored cart item quantity".to_string())
                    })?,
                })
            })
            .collect::<Result<Vec<_>, DomainError>>()?;

        Ok(Some(Cart {
            id: CartId::from_uuid(cart_row.id),
            buyer_user_id: UserId::from_uuid(cart_row.buyer_user_id),
            items,
        }))
    }

    async fn save(&self, cart: &Cart) -> Result<(), DomainError> {
        // Upsert by `buyer_user_id` (unique) rather than `id`: on a second
        // save for the same buyer, the *stored* id wins, not whatever the
        // caller happened to construct -- `RETURNING id` hands back the
        // authoritative one either way, so `cart.id` never has to be trusted.
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;
        let stored_id = sqlx::query_scalar!(
            r#"
            INSERT INTO carts (id, buyer_user_id, updated_at)
            VALUES ($1, $2, now())
            ON CONFLICT (buyer_user_id) DO UPDATE SET updated_at = now()
            RETURNING id
            "#,
            cart.id.as_uuid(),
            cart.buyer_user_id.as_uuid(),
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        sqlx::query!(r#"DELETE FROM cart_items WHERE cart_id = $1"#, stored_id)
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;

        for item in &cart.items {
            let quantity = i32::try_from(item.quantity).map_err(|_| {
                DomainError::Storage("cart item quantity exceeds the column's range".to_string())
            })?;
            sqlx::query!(
                r#"INSERT INTO cart_items (cart_id, product_id, quantity) VALUES ($1, $2, $3)"#,
                stored_id,
                item.product_id.as_uuid(),
                quantity,
            )
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;
        }

        tx.commit().await.map_err(map_sqlx)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kudicall_common::StoreId;
    use kudicall_domain::commerce::Cart;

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

    /// `cart_items.product_id` has a foreign key into `products` -- a cart
    /// line can't name a product that doesn't exist, so every fixture below
    /// needs a real one, not just `ProductId::generate()`.
    async fn seed_product(pool: &PgPool) -> ProductId {
        let owner = UserId::generate();
        seed_user(pool, owner).await;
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

        let product_id = ProductId::generate();
        sqlx::query!(
            r#"
            INSERT INTO products (id, store_id, name, price_amount, is_active, created_at, updated_at)
            VALUES ($1, $2, 'Widget', 500.00, true, now(), now())
            "#,
            product_id.as_uuid(),
            store_id.as_uuid(),
        )
        .execute(pool)
        .await
        .unwrap();
        product_id
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn missing_cart_is_none(pool: PgPool) {
        let repo = PgCartRepository::new(pool);
        assert!(repo
            .find_by_buyer(UserId::generate())
            .await
            .unwrap()
            .is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn save_then_find_round_trips_items(pool: PgPool) {
        let buyer = UserId::generate();
        seed_user(&pool, buyer).await;
        let (product_a, product_b) = (seed_product(&pool).await, seed_product(&pool).await);
        let repo = PgCartRepository::new(pool);

        let mut cart = Cart::new(CartId::generate(), buyer);
        cart.add_item(product_a, 2).unwrap();
        cart.add_item(product_b, 1).unwrap();
        repo.save(&cart).await.unwrap();

        let found = repo.find_by_buyer(buyer).await.unwrap().unwrap();
        assert_eq!(found.buyer_user_id, buyer);
        assert_eq!(found.items.len(), 2);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn saving_again_replaces_the_item_set(pool: PgPool) {
        let buyer = UserId::generate();
        seed_user(&pool, buyer).await;
        let product = seed_product(&pool).await;
        let repo = PgCartRepository::new(pool);

        let mut cart = Cart::new(CartId::generate(), buyer);
        cart.add_item(product, 1).unwrap();
        repo.save(&cart).await.unwrap();

        // Load, mutate, save again -- same buyer, same underlying cart row.
        let mut reloaded = repo.find_by_buyer(buyer).await.unwrap().unwrap();
        reloaded.set_quantity(product, 5).unwrap();
        repo.save(&reloaded).await.unwrap();

        let found = repo.find_by_buyer(buyer).await.unwrap().unwrap();
        assert_eq!(found.items.len(), 1);
        assert_eq!(found.items[0].quantity, 5);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_cleared_cart_round_trips_as_empty(pool: PgPool) {
        let buyer = UserId::generate();
        seed_user(&pool, buyer).await;
        let product = seed_product(&pool).await;
        let repo = PgCartRepository::new(pool);

        let mut cart = Cart::new(CartId::generate(), buyer);
        cart.add_item(product, 1).unwrap();
        repo.save(&cart).await.unwrap();

        cart.clear();
        repo.save(&cart).await.unwrap();

        let found = repo.find_by_buyer(buyer).await.unwrap().unwrap();
        assert!(found.items.is_empty());
    }
    #[sqlx::test(migrations = "../../migrations")]
    async fn failed_replacement_preserves_complete_previous_cart(pool: PgPool) {
        let buyer = UserId::generate();
        seed_user(&pool, buyer).await;
        let previous_product = seed_product(&pool).await;
        let replacement_product = seed_product(&pool).await;
        let repo = PgCartRepository::new(pool);
        let mut previous = Cart::new(CartId::generate(), buyer);
        previous.add_item(previous_product, 4).unwrap();
        previous.add_item(replacement_product, 2).unwrap();
        repo.save(&previous).await.unwrap();
        let stored = repo.find_by_buyer(buyer).await.unwrap().unwrap();

        let mut replacement = Cart::new(CartId::generate(), buyer);
        replacement.add_item(replacement_product, 8).unwrap();
        replacement.add_item(ProductId::generate(), 1).unwrap();
        assert!(repo.save(&replacement).await.is_err());

        let retained = repo.find_by_buyer(buyer).await.unwrap().unwrap();
        assert_eq!(retained.id, stored.id);
        assert_eq!(retained.buyer_user_id, buyer);
        assert_eq!(retained.items.len(), 2);
        for item in stored.items {
            assert!(retained.items.contains(&item));
        }
    }
}

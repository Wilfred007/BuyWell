//! `PgProductLikeRepository`: the Postgres adapter for product-like state
//! and toggling.

use std::collections::HashSet;

use async_trait::async_trait;
use kudicall_common::{Currency, Money, ProductId, StoreId, UserId};
use kudicall_domain::commerce::{
    LikedProduct, LikedProductCursor, Price, Product, ProductLikeRepository,
};
use kudicall_domain::error::DomainError;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`ProductLikeRepository`].
pub struct PgProductLikeRepository {
    pool: PgPool,
}

impl PgProductLikeRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ProductLikeRepository for PgProductLikeRepository {
    async fn is_liked(&self, product_id: ProductId, user_id: UserId) -> Result<bool, DomainError> {
        let row = sqlx::query_scalar!(
            r#"SELECT EXISTS(SELECT 1 FROM product_likes WHERE product_id = $1 AND user_id = $2) AS "exists!""#,
            product_id.as_uuid(),
            user_id.as_uuid(),
        )
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(row)
    }

    async fn like(&self, product_id: ProductId, user_id: UserId) -> Result<(), DomainError> {
        sqlx::query!(
            "INSERT INTO product_likes (product_id, user_id) VALUES ($1,$2) ON CONFLICT DO NOTHING",
            product_id.as_uuid(),
            user_id.as_uuid(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn unlike(&self, product_id: ProductId, user_id: UserId) -> Result<(), DomainError> {
        sqlx::query!(
            "DELETE FROM product_likes WHERE product_id = $1 AND user_id = $2",
            product_id.as_uuid(),
            user_id.as_uuid(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn like_count(&self, product_id: ProductId) -> Result<i64, DomainError> {
        let count = sqlx::query_scalar!(
            r#"SELECT COUNT(*) AS "count!" FROM product_likes WHERE product_id = $1"#,
            product_id.as_uuid(),
        )
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(count)
    }

    async fn list_likers(&self, product_id: ProductId) -> Result<Vec<UserId>, DomainError> {
        let rows = sqlx::query!(
            "SELECT user_id FROM product_likes WHERE product_id = $1 ORDER BY created_at DESC, user_id",
            product_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(rows
            .into_iter()
            .map(|row| UserId::from_uuid(row.user_id))
            .collect())
    }

    async fn list_liked_products_page(
        &self,
        user_id: UserId,
        after: Option<LikedProductCursor>,
        limit: u32,
    ) -> Result<Vec<LikedProduct>, DomainError> {
        // Keyset on (created_at, product_id), both descending, matching the
        // row-value comparison below. `$2`/`$3` are NULL for the first page.
        // The image is the product's lowest-position attachment; the store
        // name comes from the same join so a card needs no follow-up lookup.
        let rows = sqlx::query!(
            r#"
            SELECT p.id, p.store_id, p.name, p.description, p.price_amount,
                   p.is_active, p.created_at, p.updated_at,
                   pl.created_at AS liked_at,
                   s.name AS store_name,
                   (SELECT pi.url FROM product_images pi
                     WHERE pi.product_id = p.id
                     ORDER BY pi.position
                     LIMIT 1) AS "image_url?"
            FROM product_likes pl
            JOIN products p ON p.id = pl.product_id
            JOIN stores s ON s.id = p.store_id
            WHERE pl.user_id = $1
              AND ($2::timestamptz IS NULL OR (pl.created_at, pl.product_id) < ($2, $3::uuid))
            ORDER BY pl.created_at DESC, pl.product_id DESC
            LIMIT $4
            "#,
            user_id.as_uuid(),
            after.map(|c| c.liked_at),
            after.map(|c| c.product_id.as_uuid()),
            i64::from(limit),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        rows.into_iter()
            .map(|row| {
                let money = Money::new(row.price_amount, Currency::Ngn)?;
                Ok(LikedProduct {
                    product: Product {
                        id: ProductId::from_uuid(row.id),
                        store_id: StoreId::from_uuid(row.store_id),
                        name: row.name,
                        description: row.description,
                        price: Price::new(money)?,
                        is_active: row.is_active,
                        created_at: row.created_at,
                        updated_at: row.updated_at,
                    },
                    liked_at: row.liked_at,
                    store_name: row.store_name,
                    store_image_url: None,
                    image_url: row.image_url,
                })
            })
            .collect()
    }

    async fn list_liked_among(
        &self,
        product_ids: &[ProductId],
        user_id: UserId,
    ) -> Result<HashSet<ProductId>, DomainError> {
        let ids: Vec<uuid::Uuid> = product_ids.iter().map(|id| id.as_uuid()).collect();
        let rows = sqlx::query!(
            "SELECT product_id FROM product_likes WHERE user_id = $1 AND product_id = ANY($2)",
            user_id.as_uuid(),
            &ids,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(rows
            .into_iter()
            .map(|row| ProductId::from_uuid(row.product_id))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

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

    async fn seed_media(pool: &PgPool, owner: UserId, id: uuid::Uuid) {
        sqlx::query!(
            "INSERT INTO media (id, owner_id, kind, status, content_type, provider_ref) VALUES ($1,$2,'image','ready','image/jpeg','ref')",
            id,
            owner.as_uuid(),
        )
        .execute(pool)
        .await
        .unwrap();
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
    async fn like_then_unlike_round_trips_state(pool: PgPool) {
        let owner = UserId::generate();
        seed_user(&pool, owner).await;
        let store_id = seed_store(&pool, owner).await;
        let product_id = seed_product(&pool, store_id).await;
        let repo = PgProductLikeRepository::new(pool);

        assert!(!repo.is_liked(product_id, owner).await.unwrap());
        repo.like(product_id, owner).await.unwrap();
        assert!(repo.is_liked(product_id, owner).await.unwrap());
        assert_eq!(repo.like_count(product_id).await.unwrap(), 1);

        repo.unlike(product_id, owner).await.unwrap();
        assert!(!repo.is_liked(product_id, owner).await.unwrap());
        assert_eq!(repo.like_count(product_id).await.unwrap(), 0);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn liking_twice_is_idempotent(pool: PgPool) {
        let owner = UserId::generate();
        seed_user(&pool, owner).await;
        let store_id = seed_store(&pool, owner).await;
        let product_id = seed_product(&pool, store_id).await;
        let repo = PgProductLikeRepository::new(pool);
        repo.like(product_id, owner).await.unwrap();
        repo.like(product_id, owner).await.unwrap();
        assert_eq!(repo.like_count(product_id).await.unwrap(), 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn list_liked_among_returns_only_the_matching_subset(pool: PgPool) {
        let owner = UserId::generate();
        seed_user(&pool, owner).await;
        let store_id = seed_store(&pool, owner).await;
        let liked = seed_product(&pool, store_id).await;
        let unliked = seed_product(&pool, store_id).await;
        let repo = PgProductLikeRepository::new(pool);
        repo.like(liked, owner).await.unwrap();
        let result = repo
            .list_liked_among(&[liked, unliked], owner)
            .await
            .unwrap();
        assert_eq!(result, HashSet::from([liked]));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn liked_page_is_keyset_ordered_and_carries_display_fields(pool: PgPool) {
        let owner = UserId::generate();
        seed_user(&pool, owner).await;
        let store_id = seed_store(&pool, owner).await;
        let with_image = seed_product(&pool, store_id).await;
        let without_image = seed_product(&pool, store_id).await;
        let repo = PgProductLikeRepository::new(pool.clone());
        repo.like(with_image, owner).await.unwrap();
        repo.like(without_image, owner).await.unwrap();

        let (later, earlier) = (uuid::Uuid::new_v4(), uuid::Uuid::new_v4());
        seed_media(&pool, owner, later).await;
        seed_media(&pool, owner, earlier).await;
        sqlx::query!(
            "INSERT INTO product_images (product_id, media_id, url, position) VALUES ($1,$2,'https://cdn.test/second.jpg',1), ($1,$3,'https://cdn.test/first.jpg',0)",
            with_image.as_uuid(),
            later,
            earlier,
        )
        .execute(&pool)
        .await
        .unwrap();

        let first = repo.list_liked_products_page(owner, None, 1).await.unwrap();
        assert_eq!(first.len(), 1);
        // Liked last, so first; no image attached.
        assert_eq!(first[0].product.id, without_image);
        assert_eq!(first[0].store_name, "store");
        assert_eq!(first[0].image_url, None);
        assert_eq!(first[0].store_image_url, None);

        let second = repo
            .list_liked_products_page(owner, Some(first[0].cursor()), 5)
            .await
            .unwrap();
        assert_eq!(second.len(), 1);
        assert_eq!(second[0].product.id, with_image);
        // Lowest position wins.
        assert_eq!(
            second[0].image_url.as_deref(),
            Some("https://cdn.test/first.jpg")
        );

        let none = repo
            .list_liked_products_page(owner, Some(second[0].cursor()), 5)
            .await
            .unwrap();
        assert!(none.is_empty());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn liked_page_breaks_ties_on_product_id_and_isolates_users(pool: PgPool) {
        let owner = UserId::generate();
        let other = UserId::generate();
        seed_user(&pool, owner).await;
        seed_user(&pool, other).await;
        let store_id = seed_store(&pool, owner).await;
        let mut ids = vec![
            seed_product(&pool, store_id).await,
            seed_product(&pool, store_id).await,
            seed_product(&pool, store_id).await,
        ];
        // Same liked_at for all three: only product_id can order them.
        for id in &ids {
            sqlx::query!(
                "INSERT INTO product_likes (product_id, user_id, created_at) VALUES ($1,$2,'2026-01-01T00:00:00Z')",
                id.as_uuid(),
                owner.as_uuid(),
            )
            .execute(&pool)
            .await
            .unwrap();
        }
        ids.sort_by_key(|id| std::cmp::Reverse(id.as_uuid()));
        let repo = PgProductLikeRepository::new(pool);

        let mut seen = Vec::new();
        let mut after = None;
        loop {
            let page = repo
                .list_liked_products_page(owner, after, 1)
                .await
                .unwrap();
            let Some(row) = page.first() else { break };
            seen.push(row.product.id);
            after = Some(row.cursor());
        }
        assert_eq!(seen, ids);
        assert!(repo
            .list_liked_products_page(other, None, 10)
            .await
            .unwrap()
            .is_empty());
    }
}

//! `PgProductImageRepository`: the Postgres adapter for product images.

use async_trait::async_trait;
use kudicall_common::{MediaId, ProductId};
use kudicall_domain::commerce::{ProductImage, ProductImageRepository};
use kudicall_domain::error::DomainError;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`ProductImageRepository`].
pub struct PgProductImageRepository {
    pool: PgPool,
}

impl PgProductImageRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn row_to_product_image(
    product_id: uuid::Uuid,
    media_id: uuid::Uuid,
    url: String,
    position: i16,
    created_at: chrono::DateTime<chrono::Utc>,
) -> Result<ProductImage, DomainError> {
    let position = u8::try_from(position).map_err(|error| {
        DomainError::Storage(format!("invalid product image position: {error}"))
    })?;
    Ok(ProductImage::new(
        ProductId::from_uuid(product_id),
        MediaId::from_uuid(media_id),
        url,
        position,
        created_at,
    ))
}

#[async_trait]
impl ProductImageRepository for PgProductImageRepository {
    async fn add(&self, image: &ProductImage) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO product_images (product_id, media_id, url, position, created_at)
            VALUES ($1, $2, $3, $4, $5)
            "#,
            image.product_id.as_uuid(),
            image.media_id.as_uuid(),
            image.url,
            i16::from(image.position),
            image.created_at,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn remove(&self, product_id: ProductId, media_id: MediaId) -> Result<(), DomainError> {
        sqlx::query!(
            "DELETE FROM product_images WHERE product_id = $1 AND media_id = $2",
            product_id.as_uuid(),
            media_id.as_uuid(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn list_for_product(
        &self,
        product_id: ProductId,
    ) -> Result<Vec<ProductImage>, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT product_id, media_id, url, position, created_at
            FROM product_images
            WHERE product_id = $1
            ORDER BY position
            "#,
            product_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        rows.into_iter()
            .map(|row| {
                row_to_product_image(
                    row.product_id,
                    row.media_id,
                    row.url,
                    row.position,
                    row.created_at,
                )
            })
            .collect()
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

    async fn seed_media(pool: &PgPool, owner: UserId, provider_ref: &str) -> MediaId {
        let media_id = MediaId::generate();
        let url = format!("https://images.test/{provider_ref}");
        sqlx::query!(
            r#"INSERT INTO media (id, owner_id, kind, status, content_type, provider_ref, url)
               VALUES ($1,$2,'image','ready','image/jpeg',$3,$4)"#,
            media_id.as_uuid(),
            owner.as_uuid(),
            provider_ref,
            url,
        )
        .execute(pool)
        .await
        .unwrap();
        media_id
    }

    async fn seed_product_and_media(pool: &PgPool) -> (UserId, ProductId, MediaId) {
        let owner = UserId::generate();
        seed_user(pool, owner).await;
        let store_id = seed_store(pool, owner).await;
        let product_id = seed_product(pool, store_id).await;
        let media_id = seed_media(pool, owner, "first").await;
        (owner, product_id, media_id)
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn add_then_list_round_trips(pool: PgPool) {
        let (_owner, product_id, media_id) = seed_product_and_media(&pool).await;
        let image = ProductImage::new(
            product_id,
            media_id,
            "https://images.test/first".to_string(),
            2,
            now(),
        );
        let repo = PgProductImageRepository::new(pool);

        repo.add(&image).await.unwrap();

        assert_eq!(
            repo.list_for_product(product_id).await.unwrap(),
            vec![image]
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn list_is_ordered_by_position(pool: PgPool) {
        let (owner_id, product_id, first_media_id) = seed_product_and_media(&pool).await;
        let second_media_id = seed_media(&pool, owner_id, "second").await;
        let repo = PgProductImageRepository::new(pool);
        repo.add(&ProductImage::new(
            product_id,
            first_media_id,
            "https://images.test/first".to_string(),
            4,
            now(),
        ))
        .await
        .unwrap();
        repo.add(&ProductImage::new(
            product_id,
            second_media_id,
            "https://images.test/second".to_string(),
            1,
            now(),
        ))
        .await
        .unwrap();

        let found = repo.list_for_product(product_id).await.unwrap();
        assert_eq!(found[0].position, 1);
        assert_eq!(found[1].position, 4);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn remove_then_list_is_empty(pool: PgPool) {
        let (_owner, product_id, media_id) = seed_product_and_media(&pool).await;
        let repo = PgProductImageRepository::new(pool);
        repo.add(&ProductImage::new(
            product_id,
            media_id,
            "https://images.test/first".to_string(),
            0,
            now(),
        ))
        .await
        .unwrap();

        repo.remove(product_id, media_id).await.unwrap();

        assert!(repo.list_for_product(product_id).await.unwrap().is_empty());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn remove_is_idempotent(pool: PgPool) {
        let (_owner, product_id, media_id) = seed_product_and_media(&pool).await;
        let repo = PgProductImageRepository::new(pool);

        repo.remove(product_id, media_id).await.unwrap();
        repo.remove(product_id, media_id).await.unwrap();

        assert!(repo.list_for_product(product_id).await.unwrap().is_empty());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn deleting_product_cascades_images(pool: PgPool) {
        let (_owner, product_id, media_id) = seed_product_and_media(&pool).await;
        let repo = PgProductImageRepository::new(pool.clone());
        repo.add(&ProductImage::new(
            product_id,
            media_id,
            "https://images.test/first".to_string(),
            0,
            now(),
        ))
        .await
        .unwrap();

        sqlx::query!("DELETE FROM products WHERE id = $1", product_id.as_uuid())
            .execute(&pool)
            .await
            .unwrap();

        assert!(repo.list_for_product(product_id).await.unwrap().is_empty());
    }
}

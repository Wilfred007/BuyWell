//! `PgStoreReviewRepository`: the Postgres adapter for store review lookups
//! and persistence.

use async_trait::async_trait;
use kudicall_common::{StoreId, StoreReviewId, UserId};
use kudicall_domain::commerce::{Rating, StoreReview, StoreReviewRepository};
use kudicall_domain::error::DomainError;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`StoreReviewRepository`].
pub struct PgStoreReviewRepository {
    pool: PgPool,
}

impl PgStoreReviewRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn row_to_review(
    id: uuid::Uuid,
    store_id: uuid::Uuid,
    user_id: uuid::Uuid,
    rating: i16,
    review_text: Option<String>,
    created_at: chrono::DateTime<chrono::Utc>,
    updated_at: chrono::DateTime<chrono::Utc>,
) -> Result<StoreReview, DomainError> {
    let rating = Rating::new(u8::try_from(rating).map_err(|_| DomainError::InvalidRating)?)?;
    Ok(StoreReview {
        id: StoreReviewId::from_uuid(id),
        store_id: StoreId::from_uuid(store_id),
        user_id: UserId::from_uuid(user_id),
        rating,
        review_text,
        created_at,
        updated_at,
    })
}

#[async_trait]
impl StoreReviewRepository for PgStoreReviewRepository {
    async fn find_by_store_and_user(
        &self,
        store_id: StoreId,
        user_id: UserId,
    ) -> Result<Option<StoreReview>, DomainError> {
        let row = sqlx::query!(
            r#"SELECT id, store_id, user_id, rating, review_text, created_at, updated_at
               FROM store_reviews WHERE store_id = $1 AND user_id = $2"#,
            store_id.as_uuid(),
            user_id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;
        row.map(|row| {
            row_to_review(
                row.id,
                row.store_id,
                row.user_id,
                row.rating,
                row.review_text,
                row.created_at,
                row.updated_at,
            )
        })
        .transpose()
    }

    async fn find_by_id(&self, id: StoreReviewId) -> Result<Option<StoreReview>, DomainError> {
        let row = sqlx::query!(
            r#"SELECT id, store_id, user_id, rating, review_text, created_at, updated_at
               FROM store_reviews WHERE id = $1"#,
            id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;
        row.map(|row| {
            row_to_review(
                row.id,
                row.store_id,
                row.user_id,
                row.rating,
                row.review_text,
                row.created_at,
                row.updated_at,
            )
        })
        .transpose()
    }

    async fn list_by_store(&self, store_id: StoreId) -> Result<Vec<StoreReview>, DomainError> {
        let rows = sqlx::query!(
            r#"SELECT id, store_id, user_id, rating, review_text, created_at, updated_at
               FROM store_reviews WHERE store_id = $1 ORDER BY created_at DESC, id"#,
            store_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        rows.into_iter()
            .map(|row| {
                row_to_review(
                    row.id,
                    row.store_id,
                    row.user_id,
                    row.rating,
                    row.review_text,
                    row.created_at,
                    row.updated_at,
                )
            })
            .collect()
    }

    async fn save(&self, review: &StoreReview) -> Result<(), DomainError> {
        sqlx::query!(
            r#"INSERT INTO store_reviews (id, store_id, user_id, rating, review_text, created_at, updated_at)
               VALUES ($1,$2,$3,$4,$5,$6,$7)
               ON CONFLICT (id) DO UPDATE SET
                   rating = EXCLUDED.rating,
                   review_text = EXCLUDED.review_text,
                   updated_at = EXCLUDED.updated_at"#,
            review.id.as_uuid(),
            review.store_id.as_uuid(),
            review.user_id.as_uuid(),
            i16::from(review.rating.value()),
            review.review_text,
            review.created_at,
            review.updated_at,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn delete(&self, id: StoreReviewId) -> Result<(), DomainError> {
        sqlx::query!("DELETE FROM store_reviews WHERE id = $1", id.as_uuid())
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
    async fn save_then_find_round_trips_the_rating(pool: PgPool) {
        let owner = UserId::generate();
        seed_user(&pool, owner).await;
        let store_id = seed_store(&pool, owner).await;
        let review = StoreReview::new(
            StoreReviewId::generate(),
            store_id,
            owner,
            Rating::new(4).unwrap(),
            Some("Great food".to_string()),
            Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
        );
        let repo = PgStoreReviewRepository::new(pool);
        repo.save(&review).await.unwrap();
        let found = repo
            .find_by_store_and_user(store_id, owner)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.rating.value(), 4);
        assert_eq!(found.review_text.as_deref(), Some("Great food"));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_second_save_upserts_rather_than_duplicating(pool: PgPool) {
        let owner = UserId::generate();
        seed_user(&pool, owner).await;
        let store_id = seed_store(&pool, owner).await;
        let review_id = StoreReviewId::generate();
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let repo = PgStoreReviewRepository::new(pool);
        repo.save(&StoreReview::new(
            review_id,
            store_id,
            owner,
            Rating::new(2).unwrap(),
            None,
            now,
        ))
        .await
        .unwrap();
        repo.save(&StoreReview::new(
            review_id,
            store_id,
            owner,
            Rating::new(5).unwrap(),
            Some("Changed my mind".to_string()),
            now,
        ))
        .await
        .unwrap();
        let list = repo.list_by_store(store_id).await.unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].rating.value(), 5);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn delete_removes_the_row(pool: PgPool) {
        let owner = UserId::generate();
        seed_user(&pool, owner).await;
        let store_id = seed_store(&pool, owner).await;
        let review = StoreReview::new(
            StoreReviewId::generate(),
            store_id,
            owner,
            Rating::new(3).unwrap(),
            None,
            Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
        );
        let repo = PgStoreReviewRepository::new(pool);
        repo.save(&review).await.unwrap();
        repo.delete(review.id).await.unwrap();
        assert!(repo.find_by_id(review.id).await.unwrap().is_none());
    }
}

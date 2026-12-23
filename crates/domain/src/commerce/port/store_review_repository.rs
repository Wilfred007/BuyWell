//! The [`StoreReviewRepository`] port: store review lookups and persistence.

use kudicall_common::{StoreId, StoreReviewId, UserId};

use crate::commerce::entity::StoreReview;
use crate::error::DomainError;

/// Store review lookups and persistence.
#[async_trait::async_trait]
pub trait StoreReviewRepository: Send + Sync {
    /// Find one user's review of one store, if any.
    async fn find_by_store_and_user(
        &self,
        store_id: StoreId,
        user_id: UserId,
    ) -> Result<Option<StoreReview>, DomainError>;

    /// Find a review by id.
    async fn find_by_id(&self, id: StoreReviewId) -> Result<Option<StoreReview>, DomainError>;

    /// List every review of a store, newest first.
    async fn list_by_store(&self, store_id: StoreId) -> Result<Vec<StoreReview>, DomainError>;

    /// Insert a new review, or update an existing one with the same `id`.
    async fn save(&self, review: &StoreReview) -> Result<(), DomainError>;

    /// Delete a review by id.
    async fn delete(&self, id: StoreReviewId) -> Result<(), DomainError>;
}

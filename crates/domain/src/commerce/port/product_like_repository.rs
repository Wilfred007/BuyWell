//! The [`ProductLikeRepository`] port: product-like lookups and toggling.

use std::collections::HashSet;

use kudicall_common::{ProductId, UserId};

use crate::commerce::{LikedProduct, LikedProductCursor};
use crate::error::DomainError;

/// Product like state, toggling, and read projections.
#[async_trait::async_trait]
pub trait ProductLikeRepository: Send + Sync {
    /// Whether `user_id` currently likes `product_id`.
    async fn is_liked(&self, product_id: ProductId, user_id: UserId) -> Result<bool, DomainError>;

    /// Record a like. Liking an already-liked product is a no-op.
    async fn like(&self, product_id: ProductId, user_id: UserId) -> Result<(), DomainError>;

    /// Remove a like. Unliking a product that was not liked is a no-op.
    async fn unlike(&self, product_id: ProductId, user_id: UserId) -> Result<(), DomainError>;

    /// How many users currently like a product.
    async fn like_count(&self, product_id: ProductId) -> Result<i64, DomainError>;

    /// List the ids of users who currently like a product, newest first.
    async fn list_likers(&self, product_id: ProductId) -> Result<Vec<UserId>, DomainError>;

    /// One keyset page of the products `user_id` likes, ordered `liked_at
    /// DESC, product_id DESC`, each with its store name and first image.
    /// Returns at most `limit` rows strictly after `after` (from the start
    /// when `None`). Callers ask for one more than they show to learn whether
    /// another page exists.
    async fn list_liked_products_page(
        &self,
        user_id: UserId,
        after: Option<LikedProductCursor>,
        limit: u32,
    ) -> Result<Vec<LikedProduct>, DomainError>;

    /// Of `product_ids`, return the subset `user_id` currently likes — one
    /// query for a whole product grid rather than one per product.
    async fn list_liked_among(
        &self,
        product_ids: &[ProductId],
        user_id: UserId,
    ) -> Result<HashSet<ProductId>, DomainError>;
}

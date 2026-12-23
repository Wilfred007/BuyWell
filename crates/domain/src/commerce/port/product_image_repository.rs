//! The [`ProductImageRepository`] port for product-image attachments.

use kudicall_common::{MediaId, ProductId};

use crate::commerce::entity::ProductImage;
use crate::error::DomainError;

/// Reads and writes a product's image attachments.
#[async_trait::async_trait]
pub trait ProductImageRepository: Send + Sync {
    /// Attach a new image. Caller has already validated media ownership,
    /// the five-image cap, and position uniqueness.
    async fn add(&self, image: &ProductImage) -> Result<(), DomainError>;

    /// Detach an image. Not-currently-attached is a no-op.
    async fn remove(&self, product_id: ProductId, media_id: MediaId) -> Result<(), DomainError>;

    /// Every image on a product, ordered by position.
    async fn list_for_product(
        &self,
        product_id: ProductId,
    ) -> Result<Vec<ProductImage>, DomainError>;
}

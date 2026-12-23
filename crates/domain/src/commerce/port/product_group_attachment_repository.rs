//! The [`ProductGroupAttachmentRepository`] port: which
//! [`ProductGroup`](crate::commerce::entity::ProductGroup)s are attached to a
//! product as a required complimentary selection or an optional extras
//! add-on.

use kudicall_common::{ProductGroupId, ProductId};

use crate::commerce::entity::{ProductComplimentaryGroup, ProductExtrasGroup};
use crate::error::DomainError;

/// Reads and writes a product's complimentary and extras group attachments.
#[async_trait::async_trait]
pub trait ProductGroupAttachmentRepository: Send + Sync {
    /// Attach `group_id` to `product_id` as a required selection.
    /// Re-attaching the same pair overwrites the selection range.
    async fn attach_complimentary(
        &self,
        attachment: &ProductComplimentaryGroup,
    ) -> Result<(), DomainError>;

    /// Detach a complimentary attachment. Not-currently-attached is a no-op.
    async fn detach_complimentary(
        &self,
        product_id: ProductId,
        group_id: ProductGroupId,
    ) -> Result<(), DomainError>;

    /// Every complimentary attachment on a product.
    async fn list_complimentary_for_product(
        &self,
        product_id: ProductId,
    ) -> Result<Vec<ProductComplimentaryGroup>, DomainError>;

    /// Attach `group_id` to `product_id` as an optional add-on.
    /// Already-attached is a no-op.
    async fn attach_extras(
        &self,
        product_id: ProductId,
        group_id: ProductGroupId,
    ) -> Result<(), DomainError>;

    /// Detach an extras attachment. Not-currently-attached is a no-op.
    async fn detach_extras(
        &self,
        product_id: ProductId,
        group_id: ProductGroupId,
    ) -> Result<(), DomainError>;

    /// Every extras attachment on a product.
    async fn list_extras_for_product(
        &self,
        product_id: ProductId,
    ) -> Result<Vec<ProductExtrasGroup>, DomainError>;
}

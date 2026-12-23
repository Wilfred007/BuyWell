//! The [`ProductGroupRepository`] port: store-scoped product group lookups
//! and persistence.

use kudicall_common::{ProductGroupId, ProductId, StoreId};

use crate::commerce::entity::ProductGroup;
use crate::error::DomainError;

/// Store-scoped product group lookups and persistence.
#[async_trait::async_trait]
pub trait ProductGroupRepository: Send + Sync {
    /// Find a group by id.
    async fn find_by_id(&self, id: ProductGroupId) -> Result<Option<ProductGroup>, DomainError>;

    /// List every group a store has defined.
    async fn list_by_store(&self, store_id: StoreId) -> Result<Vec<ProductGroup>, DomainError>;

    /// Insert a new group, or update an existing one with the same `id`.
    async fn save(&self, group: &ProductGroup) -> Result<(), DomainError>;

    /// Delete a group. Products previously assigned to it become
    /// ungrouped, not deleted.
    async fn delete(&self, id: ProductGroupId) -> Result<(), DomainError>;

    /// List every product id currently assigned to a group.
    async fn list_members(&self, group_id: ProductGroupId) -> Result<Vec<ProductId>, DomainError>;

    /// Assign a product to a group. A product may belong to more than one
    /// group; assigning it to one already holding it is a no-op.
    async fn add_member(
        &self,
        group_id: ProductGroupId,
        product_id: ProductId,
    ) -> Result<(), DomainError>;

    /// Remove a product from a group. Removing a membership that does not
    /// exist is a no-op.
    async fn remove_member(
        &self,
        group_id: ProductGroupId,
        product_id: ProductId,
    ) -> Result<(), DomainError>;
}

//! The [`StoreCategoryRepository`] port: the shared store-taxonomy CRUD
//! (admin-managed) plus store↔category assignment.

use kudicall_common::{StoreCategoryId, StoreId};

use crate::commerce::entity::StoreCategory;
use crate::error::DomainError;

/// Reads and writes the shared store-taxonomy category list and store
/// assignments into it.
#[async_trait::async_trait]
pub trait StoreCategoryRepository: Send + Sync {
    /// Insert a new category row.
    async fn create(&self, category: &StoreCategory) -> Result<StoreCategory, DomainError>;

    /// Find one category by id, active or not.
    async fn find_by_id(&self, id: StoreCategoryId) -> Result<Option<StoreCategory>, DomainError>;

    /// Every active category, in name order — the public/store-owner-facing
    /// picker list.
    async fn list_active(&self) -> Result<Vec<StoreCategory>, DomainError>;

    /// Every category, active or not, in name order — the admin management
    /// list.
    async fn list_all(&self) -> Result<Vec<StoreCategory>, DomainError>;

    /// Full-row overwrite by `category.id`.
    async fn save(&self, category: &StoreCategory) -> Result<(), DomainError>;

    /// Hard-delete a category. Assignments referencing it are removed by the
    /// DB's `ON DELETE CASCADE`, not by this call.
    async fn delete(&self, id: StoreCategoryId) -> Result<(), DomainError>;

    /// Tag `store_id` with `category_id`. Already-assigned is a no-op.
    async fn assign(
        &self,
        store_id: StoreId,
        category_id: StoreCategoryId,
    ) -> Result<(), DomainError>;

    /// Remove `store_id`'s tag on `category_id`. Not-currently-assigned is a
    /// no-op.
    async fn unassign(
        &self,
        store_id: StoreId,
        category_id: StoreCategoryId,
    ) -> Result<(), DomainError>;

    /// Every category `store_id` is tagged with.
    async fn list_for_store(&self, store_id: StoreId) -> Result<Vec<StoreCategory>, DomainError>;

    /// Every store tagged with `category_id`.
    async fn list_stores_for_category(
        &self,
        category_id: StoreCategoryId,
    ) -> Result<Vec<StoreId>, DomainError>;
}

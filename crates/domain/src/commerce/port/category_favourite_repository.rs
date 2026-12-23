//! The [`CategoryFavouriteRepository`] port.

use kudicall_common::{StoreCategoryId, UserId};

use crate::commerce::entity::StoreCategory;
use crate::error::DomainError;

/// Manages a user's favourited store-taxonomy categories. `add`/`remove` are
/// both idempotent — a favourite is a boolean relationship-edge, not a
/// singular owned resource, mirroring
/// [`KeywordFavouriteRepository`](crate::catalog::port::KeywordFavouriteRepository).
#[async_trait::async_trait]
pub trait CategoryFavouriteRepository: Send + Sync {
    /// Favourite `category_id` for `user_id`. Already-favourited is a no-op.
    async fn add(&self, user_id: UserId, category_id: StoreCategoryId) -> Result<(), DomainError>;

    /// Unfavourite `category_id` for `user_id`. Not-currently-favourited is a
    /// no-op.
    async fn remove(
        &self,
        user_id: UserId,
        category_id: StoreCategoryId,
    ) -> Result<(), DomainError>;

    /// Every category `user_id` has favourited, newest first.
    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<StoreCategory>, DomainError>;
}

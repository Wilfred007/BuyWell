//! The [`UserCategoryRepository`] port: a user's own private categories.

use kudicall_common::{UserCategoryId, UserId};

use crate::commerce::entity::UserCategory;
use crate::error::DomainError;

/// Reads and writes a user's own private categories.
#[async_trait::async_trait]
pub trait UserCategoryRepository: Send + Sync {
    /// Insert a new category row. The DB's `UNIQUE (user_id, name)`
    /// constraint is the authoritative guard against a duplicate name for
    /// the same user; a violation surfaces as [`DomainError::Storage`].
    async fn create(&self, category: &UserCategory) -> Result<UserCategory, DomainError>;

    /// Fetch one category scoped by `user_id AND id`. `Ok(None)` whether the
    /// id never existed or belongs to someone else — no separate ownership
    /// check, no oracle, mirroring `AddressRepository::find_by_id`.
    async fn find_by_id(
        &self,
        user_id: UserId,
        id: UserCategoryId,
    ) -> Result<Option<UserCategory>, DomainError>;

    /// List every category `user_id` owns, most-recently-created first.
    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<UserCategory>, DomainError>;

    /// Full-row overwrite by `category.id`, scoped defensively by
    /// `category.user_id` in the `WHERE` clause even though the caller has
    /// already resolved ownership via `find_by_id`.
    async fn save(&self, category: &UserCategory) -> Result<(), DomainError>;

    /// Delete scoped by `user_id AND id`. Same not-found semantics as
    /// `find_by_id`.
    async fn delete(&self, user_id: UserId, id: UserCategoryId) -> Result<(), DomainError>;
}

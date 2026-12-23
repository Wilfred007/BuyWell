//! The [`AddressRepository`] port: a user's saved delivery addresses.

use kudicall_common::{AddressId, UserId};

use crate::error::DomainError;
use crate::geo::entity::Address;

/// Reads and writes a user's saved delivery addresses.
#[async_trait::async_trait]
pub trait AddressRepository: Send + Sync {
    /// Insert a new address row.
    async fn create(&self, address: &Address) -> Result<Address, DomainError>;

    /// Fetch one address scoped by `user_id AND id`. `Ok(None)` whether the
    /// id never existed or belongs to someone else — no separate ownership
    /// check, no oracle. The load half of the app layer's load-merge-save
    /// update, the same split `UserRepository::find_by_id`/`save_profile`
    /// uses.
    async fn find_by_id(
        &self,
        user_id: UserId,
        id: AddressId,
    ) -> Result<Option<Address>, DomainError>;

    /// List every address for `user_id`, most-recently-created first.
    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<Address>, DomainError>;

    /// Full-row overwrite by `address.id`, scoped defensively by
    /// `address.user_id` in the `WHERE` clause even though the caller has
    /// already resolved ownership via `find_by_id`. Does **not** change
    /// `is_default` semantics beyond persisting whatever value `address`
    /// already carries — callers that only mean to edit descriptive fields
    /// must round-trip the value they loaded, never flip it blind.
    async fn save(&self, address: &Address) -> Result<(), DomainError>;

    /// Delete scoped by `user_id AND id`. Same not-found semantics as
    /// `find_by_id`.
    async fn delete(&self, user_id: UserId, id: AddressId) -> Result<(), DomainError>;

    /// Unset the previous default (if any) and set `id` as the new default,
    /// scoped to `user_id`, inside one DB transaction. Zero rows affected on
    /// the "set new default" half means `id` doesn't belong to `user_id` —
    /// roll back and return [`DomainError::AddressNotFound`], never silently
    /// leave the user with no default. The DB partial unique index is the
    /// backstop against a concurrent racing call, not the primary mechanism
    /// — the transaction is.
    async fn set_default(&self, user_id: UserId, id: AddressId) -> Result<Address, DomainError>;
}

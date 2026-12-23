//! The [`KeywordFavouriteRepository`] port.

use kudicall_common::{KeywordId, UserId};

use crate::catalog::entity::Keyword;
use crate::error::DomainError;

/// Manages a user's favourited keywords. `add`/`remove` are both idempotent —
/// a favourite is a boolean relationship-edge, not a singular owned resource,
/// so there is no identity to 404 on (spec `2026-08-05-catalog-keywords.md`
/// §3 — a deliberate deviation from `AddressRepository::delete`'s
/// not-found-on-missing convention).
#[async_trait::async_trait]
pub trait KeywordFavouriteRepository: Send + Sync {
    /// Favourite `keyword_id` for `user_id`. Already-favourited is a no-op.
    async fn add(&self, user_id: UserId, keyword_id: KeywordId) -> Result<(), DomainError>;

    /// Unfavourite `keyword_id` for `user_id`. Not-currently-favourited is a
    /// no-op.
    async fn remove(&self, user_id: UserId, keyword_id: KeywordId) -> Result<(), DomainError>;

    /// Every keyword `user_id` has favourited, newest first.
    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<Keyword>, DomainError>;
}

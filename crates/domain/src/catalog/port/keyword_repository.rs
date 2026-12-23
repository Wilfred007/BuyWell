//! The [`KeywordRepository`] port.

use kudicall_common::KeywordId;

use crate::catalog::entity::Keyword;
use crate::error::DomainError;

/// Reads the catalog keyword taxonomy. No `create`/`update` — curation is a
/// future admin slice (spec `2026-08-05-catalog-keywords.md` §2).
#[async_trait::async_trait]
pub trait KeywordRepository: Send + Sync {
    /// Every keyword with `is_active = true`.
    async fn list_active(&self) -> Result<Vec<Keyword>, DomainError>;

    /// Fetch one keyword by id, active or not — the caller decides what an
    /// inactive keyword means (`FavouriteKeyword` rejects it).
    async fn find_by_id(&self, id: KeywordId) -> Result<Option<Keyword>, DomainError>;
}

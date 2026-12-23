//! The [`MediaRepository`] port: a user's uploaded media objects.

use kudicall_common::{MediaId, UserId};

use crate::error::DomainError;
use crate::media::entity::Media;

/// Persistence for media objects. Plain, non-transactional — mirrors
/// `AddressRepository`, not `IdentityUnitOfWork`; no multi-step invariant
/// here needs a lock.
#[async_trait::async_trait]
pub trait MediaRepository: Send + Sync {
    /// Insert a new (always `Pending`) media row.
    async fn create(&self, media: &Media) -> Result<(), DomainError>;

    /// Fetch one media object scoped by `owner_id AND id`. `Ok(None)`
    /// whether the id never existed or belongs to someone else — no
    /// separate ownership check, no oracle. Mirrors
    /// `AddressRepository::find_by_id`'s scoping.
    async fn find_by_id(&self, owner_id: UserId, id: MediaId)
        -> Result<Option<Media>, DomainError>;

    /// Full-row overwrite by `media.id` — the caller (`ConfirmMedia`) has
    /// already loaded and mutated the entity via `Media::mark_ready`.
    async fn save(&self, media: &Media) -> Result<(), DomainError>;

    /// Delete scoped by `owner_id AND id`. Same not-found semantics as
    /// `find_by_id`.
    async fn delete(&self, owner_id: UserId, id: MediaId) -> Result<(), DomainError>;
}

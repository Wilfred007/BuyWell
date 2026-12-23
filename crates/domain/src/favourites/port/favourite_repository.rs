//! The [`FavouriteRepository`] port.

use async_trait::async_trait;
use kudicall_common::UserId;

use crate::error::DomainError;
use crate::favourites::entity::{
    AddOutcome, FavouriteCursor, FavouriteFilter, FavouriteRemoval, FavouriteView, NewFavourite,
};

/// Persistence and eligibility for favourites.
///
/// `add` and `remove` each run as one transaction inside the adapter, so the
/// rate-limit check, eligibility read, write, audit row and idempotency record
/// commit together. The use case layer never sees a transaction.
#[async_trait]
pub trait FavouriteRepository: Send + Sync {
    /// Favourite a subject for the caller, or refresh an existing favourite
    /// (moving it to the top of the list).
    ///
    /// Eligibility is resolved from canonical data inside the transaction; the
    /// categories on the returned view are derived, never supplied.
    ///
    /// # Errors
    ///
    /// - [`DomainError::FavouriteRateLimited`] past the per-minute mutation cap.
    /// - [`DomainError::FavouriteIdempotencyKeyReused`] if the key was used for a
    ///   different request.
    /// - [`DomainError::FavouriteSubjectNotFound`] if the subject is missing or
    ///   ineligible for the caller.
    async fn add(&self, new: &NewFavourite) -> Result<AddOutcome, DomainError>;

    /// Remove the caller's favourite of a subject, with every derived category.
    /// Removing one that does not exist succeeds.
    ///
    /// # Errors
    ///
    /// [`DomainError::FavouriteRateLimited`] and
    /// [`DomainError::FavouriteIdempotencyKeyReused`], as for `add`.
    async fn remove(&self, remove: &FavouriteRemoval) -> Result<(), DomainError>;

    /// The caller's favourites, newest first (`updated_at DESC, id DESC`),
    /// strictly after `after` when given. Subjects that are suspended, deleted,
    /// blocked or otherwise no longer visible to the caller are left out
    /// without deleting their favourite. Returns at most `limit` rows.
    async fn list(
        &self,
        owner: UserId,
        filter: &FavouriteFilter,
        after: Option<&FavouriteCursor>,
        limit: i64,
    ) -> Result<Vec<FavouriteView>, DomainError>;
}

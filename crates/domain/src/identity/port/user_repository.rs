//! The [`UserRepository`] port: non-transactional user profile reads/writes.
//! The transactional auth path (registration, refresh) uses
//! [`IdentityUnitOfWork`](super::IdentityUnitOfWork) instead — this port
//! mirrors [`AdminRepository`](super::AdminRepository)'s split for the same
//! reason: a plain profile read or single-row update needs no explicit
//! transaction control.

use crate::error::DomainError;
use crate::identity::{Profile, User};
use kudicall_common::UserId;

/// Reads and writes a user's profile data.
#[async_trait::async_trait]
pub trait UserRepository: Send + Sync {
    /// Find a user by id, or `None` if it does not exist.
    async fn find_by_id(&self, id: UserId) -> Result<Option<User>, DomainError>;

    /// Persist a user's profile fields. Overwrites every field in `profile`
    /// (the caller — the `UpdateProfile` use case — has already merged
    /// unchanged fields from the current value, so this is a full replace,
    /// not a partial patch at the repository layer).
    async fn save_profile(&self, id: UserId, profile: &Profile) -> Result<(), DomainError>;
}

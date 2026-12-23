//! The [`PhoneHashRegistrar`] port — called by identity's `VerifyOtp` once a
//! phone verifies, so this user becomes matchable by others' contact syncs.

use kudicall_common::UserId;

use crate::error::DomainError;
use crate::identity::PhoneNumber;

/// Registers (or refreshes) a user's phone hash for discovery.
#[async_trait::async_trait]
pub trait PhoneHashRegistrar: Send + Sync {
    /// Upsert semantics — safe to call on every successful login, not only
    /// the first. `VerifyOtp` calls this unconditionally and treats a
    /// failure as non-fatal (see that use case's doc comment).
    async fn register(&self, user_id: UserId, phone: &PhoneNumber) -> Result<(), DomainError>;
}

//! The [`AdminOtpChallengeRepository`] port: the non-transactional write for an
//! admin second-factor OTP challenge. The transactional verify path (Adm-b2)
//! uses an admin unit-of-work instead.

use crate::error::DomainError;
use crate::identity::AdminOtpChallenge;

/// Persists admin second-factor OTP challenges.
#[async_trait::async_trait]
pub trait AdminOtpChallengeRepository: Send + Sync {
    /// Insert a freshly built admin OTP challenge. Atomic in the implementation.
    async fn insert(&self, challenge: &AdminOtpChallenge) -> Result<(), DomainError>;
}

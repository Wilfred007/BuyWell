//! The [`OtpChallengeRepository`] port: non-transactional challenge writes and
//! the rate-limit read used by `RequestOtp`. The transactional verify path uses
//! [`IdentityUnitOfWork`](crate::identity::port::IdentityUnitOfWork) instead.

use crate::error::DomainError;
use crate::identity::{OtpChallenge, PhoneNumber};
use chrono::{DateTime, Utc};

/// Persists OTP challenges and answers the rate-limit query.
#[async_trait::async_trait]
pub trait OtpChallengeRepository: Send + Sync {
    /// Insert a freshly built challenge. Atomic in the implementation.
    async fn insert(&self, challenge: &OtpChallenge) -> Result<(), DomainError>;

    /// Count challenges created for `phone` at or after `since` — the basis for
    /// the resend cooldown and hourly cap.
    async fn count_recent_for_phone(
        &self,
        phone: &PhoneNumber,
        since: DateTime<Utc>,
    ) -> Result<i64, DomainError>;
}

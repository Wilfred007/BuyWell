//! The [`AdminOtpChallenge`] entity: the admin login's second-factor OTP
//! lifecycle. Same correctness core as the user `OtpChallenge` (a consumed or
//! expired challenge can never verify; attempts are hard-capped — the Q-13
//! backdoor is impossible), but keyed by admin rather than phone. Holds no
//! secret and does no crypto: the constant-time compare is an infra port.

use crate::error::DomainError;
use crate::identity::value_object::OtpCodeHash;
use chrono::{DateTime, Duration, Utc};
use kudicall_common::{AdminId, OtpChallengeId};

/// One admin second-factor OTP challenge.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminOtpChallenge {
    /// Unique identifier.
    pub id: OtpChallengeId,
    /// The admin this challenge authenticates.
    pub admin_id: AdminId,
    /// `HMAC-SHA256(pepper, code)` — the stored digest, never the code.
    pub code_hash: OtpCodeHash,
    /// Instant at and after which the challenge is expired.
    pub expires_at: DateTime<Utc>,
    /// Number of failed verify attempts so far.
    pub attempts: i32,
    /// Maximum failed attempts before the challenge locks.
    pub max_attempts: i32,
    /// When the challenge was consumed (single-use), if it has been.
    pub consumed_at: Option<DateTime<Utc>>,
    /// When the challenge was created.
    pub created_at: DateTime<Utc>,
}

impl AdminOtpChallenge {
    /// Build a fresh challenge: zero attempts, unconsumed, expiring `ttl` after
    /// `now`.
    pub fn new(
        id: OtpChallengeId,
        admin_id: AdminId,
        code_hash: OtpCodeHash,
        now: DateTime<Utc>,
        ttl: Duration,
        max_attempts: i32,
    ) -> Self {
        Self {
            id,
            admin_id,
            code_hash,
            expires_at: now + ttl,
            attempts: 0,
            max_attempts,
            consumed_at: None,
            created_at: now,
        }
    }

    /// Whether the challenge has been consumed.
    pub fn is_consumed(&self) -> bool {
        self.consumed_at.is_some()
    }

    /// Whether the challenge may still be verified at `now`. Consumed is
    /// reported before expiry, and expiry before attempt-exhaustion, so the
    /// caller maps each to the right response.
    ///
    /// # Errors
    /// [`DomainError::OtpConsumed`], [`DomainError::OtpExpired`], or
    /// [`DomainError::OtpMaxAttempts`].
    pub fn can_verify(&self, now: DateTime<Utc>) -> Result<(), DomainError> {
        if self.is_consumed() {
            Err(DomainError::OtpConsumed)
        } else if now >= self.expires_at {
            Err(DomainError::OtpExpired)
        } else if self.attempts >= self.max_attempts {
            Err(DomainError::OtpMaxAttempts)
        } else {
            Ok(())
        }
    }

    /// Record a failed verify attempt.
    pub fn register_failed_attempt(&mut self) {
        self.attempts += 1;
    }

    /// Mark the challenge consumed at `now` (single-use).
    pub fn consume(&mut self, now: DateTime<Utc>) {
        self.consumed_at = Some(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn t0() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn challenge() -> AdminOtpChallenge {
        AdminOtpChallenge::new(
            OtpChallengeId::generate(),
            AdminId::generate(),
            OtpCodeHash::new(vec![1, 2, 3, 4]),
            t0(),
            Duration::minutes(10),
            5,
        )
    }

    #[test]
    fn fresh_challenge_can_verify() {
        assert_eq!(challenge().can_verify(t0()), Ok(()));
    }

    #[test]
    fn consumed_challenge_cannot_verify() {
        let mut c = challenge();
        c.consume(t0());
        assert_eq!(c.can_verify(t0()), Err(DomainError::OtpConsumed));
    }

    #[test]
    fn expired_challenge_cannot_verify() {
        let c = challenge();
        assert_eq!(
            c.can_verify(t0() + Duration::minutes(10)),
            Err(DomainError::OtpExpired)
        );
    }

    #[test]
    fn attempt_exhaustion_cannot_verify() {
        let mut c = challenge();
        for _ in 0..5 {
            c.register_failed_attempt();
        }
        assert_eq!(c.can_verify(t0()), Err(DomainError::OtpMaxAttempts));
    }

    #[test]
    fn consumed_is_reported_before_expiry() {
        // A consumed AND expired challenge reports consumed first.
        let mut c = challenge();
        c.consume(t0());
        assert_eq!(
            c.can_verify(t0() + Duration::minutes(20)),
            Err(DomainError::OtpConsumed)
        );
    }
}

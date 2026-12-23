//! The [`OtpChallenge`] entity: a single request-otp/verify-otp lifecycle and
//! all its pure state logic. This is the correctness core that makes the legacy
//! Q-13 backdoor impossible — a consumed or expired challenge can never verify,
//! and attempts are hard-capped. It holds no secret and performs no crypto: the
//! constant-time hash compare is an infra port (the pepper lives there).

use crate::error::DomainError;
use crate::identity::value_object::{OtpCodeHash, OtpPurpose, PhoneNumber};
use chrono::{DateTime, Duration, Utc};
use kudicall_common::OtpChallengeId;

/// One OTP challenge: the stored hash of a code issued to a phone, with its
/// expiry, attempt counter, and single-use consumption marker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtpChallenge {
    /// Unique identifier (the `challenge_id` returned to the client).
    pub id: OtpChallengeId,
    /// The phone the code was sent to.
    pub phone: PhoneNumber,
    /// `HMAC-SHA256(pepper, code)` — the stored digest, never the code.
    pub code_hash: OtpCodeHash,
    /// What the challenge is for.
    pub purpose: OtpPurpose,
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

impl OtpChallenge {
    /// Build a fresh challenge: zero attempts, unconsumed, expiring `ttl` after
    /// `now`. `now` comes from the caller's injected `Clock`.
    pub fn new(
        id: OtpChallengeId,
        phone: PhoneNumber,
        code_hash: OtpCodeHash,
        purpose: OtpPurpose,
        now: DateTime<Utc>,
        ttl: Duration,
        max_attempts: i32,
    ) -> Self {
        Self {
            id,
            phone,
            code_hash,
            purpose,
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

    /// Check whether the challenge may still be verified at `now`. Consumed is
    /// reported before expiry, and expiry before attempt-exhaustion, so the
    /// caller can map each to the right response.
    ///
    /// # Errors
    /// - [`DomainError::OtpConsumed`] if already consumed.
    /// - [`DomainError::OtpExpired`] if `now >= expires_at`.
    /// - [`DomainError::OtpMaxAttempts`] if no attempts remain.
    pub fn check_verifiable(&self, now: DateTime<Utc>) -> Result<(), DomainError> {
        if self.is_consumed() {
            return Err(DomainError::OtpConsumed);
        }
        if now >= self.expires_at {
            return Err(DomainError::OtpExpired);
        }
        if self.attempts >= self.max_attempts {
            return Err(DomainError::OtpMaxAttempts);
        }
        Ok(())
    }

    /// Record one failed verification attempt.
    pub fn record_failed_attempt(&mut self) {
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
    use crate::identity::value_object::{OtpCodeHash, OtpPurpose, PhoneNumber};
    use chrono::{Duration, TimeZone};
    use kudicall_common::OtpChallengeId;
    use proptest::prelude::*;

    fn t0() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn challenge(now: DateTime<Utc>, ttl_secs: i64, max: i32) -> OtpChallenge {
        OtpChallenge::new(
            OtpChallengeId::generate(),
            PhoneNumber::parse("+2348012345678").unwrap(),
            OtpCodeHash::new(vec![9; 32]),
            OtpPurpose::UserAuth,
            now,
            Duration::seconds(ttl_secs),
            max,
        )
    }

    #[test]
    fn fresh_challenge_is_verifiable() {
        let c = challenge(t0(), 300, 5);
        assert_eq!(c.check_verifiable(t0()), Ok(()));
        assert_eq!(c.attempts, 0);
        assert!(!c.is_consumed());
        assert_eq!(c.expires_at, t0() + Duration::seconds(300));
    }

    #[test]
    fn expired_challenge_never_verifies() {
        let c = challenge(t0(), 300, 5);
        let after = t0() + Duration::seconds(301);
        assert_eq!(c.check_verifiable(after), Err(DomainError::OtpExpired));
        // exactly at expiry is expired (>= boundary)
        assert_eq!(
            c.check_verifiable(t0() + Duration::seconds(300)),
            Err(DomainError::OtpExpired)
        );
    }

    #[test]
    fn consumed_challenge_never_verifies_even_before_expiry() {
        let mut c = challenge(t0(), 300, 5);
        c.consume(t0() + Duration::seconds(10));
        assert!(c.is_consumed());
        assert_eq!(
            c.check_verifiable(t0() + Duration::seconds(20)),
            Err(DomainError::OtpConsumed)
        );
    }

    #[test]
    fn attempts_lock_at_max() {
        let mut c = challenge(t0(), 300, 3);
        c.record_failed_attempt();
        c.record_failed_attempt();
        assert_eq!(c.check_verifiable(t0()), Ok(())); // 2 < 3, still ok
        c.record_failed_attempt();
        assert_eq!(c.attempts, 3);
        assert_eq!(c.check_verifiable(t0()), Err(DomainError::OtpMaxAttempts));
    }

    #[test]
    fn consumed_takes_precedence_over_expired_and_attempts() {
        let mut c = challenge(t0(), 300, 1);
        c.record_failed_attempt(); // attempts == max
        c.consume(t0());
        // consumed reported first, regardless of the other two conditions
        assert_eq!(
            c.check_verifiable(t0() + Duration::seconds(999)),
            Err(DomainError::OtpConsumed)
        );
    }

    proptest! {
        #[test]
        fn attempts_are_monotonic_and_lock(max in 1i32..10, extra in 0i32..5) {
            let mut c = challenge(t0(), 300, max);
            for _ in 0..max { c.record_failed_attempt(); }
            prop_assert_eq!(c.attempts, max);
            prop_assert_eq!(c.check_verifiable(t0()), Err(DomainError::OtpMaxAttempts));
            // further failures never make it verifiable again
            for _ in 0..extra { c.record_failed_attempt(); }
            prop_assert_eq!(c.check_verifiable(t0()), Err(DomainError::OtpMaxAttempts));
        }

        #[test]
        fn consumed_is_never_verifiable(offset_secs in -1000i64..1000) {
            let mut c = challenge(t0(), 300, 5);
            c.consume(t0());
            let probe = t0() + Duration::seconds(offset_secs);
            prop_assert_eq!(c.check_verifiable(probe), Err(DomainError::OtpConsumed));
        }

        #[test]
        fn expired_is_never_verifiable_when_unconsumed(offset_secs in 300i64..100_000) {
            let c = challenge(t0(), 300, 5);
            let probe = t0() + Duration::seconds(offset_secs);
            prop_assert_eq!(c.check_verifiable(probe), Err(DomainError::OtpExpired));
        }
    }
}

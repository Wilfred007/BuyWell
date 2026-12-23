//! The [`PinState`] entity: everything the system remembers about one user's
//! transaction PIN — the digest, the wrong-guess counter with its lockout, and
//! the short window opened by a verified reset OTP. All pure logic; hashing is
//! the `PinHasher` port and persistence is the `PinUnitOfWork` port.
//!
//! The lockout exists because a six-digit PIN has only a million values: without
//! it, an attacker holding a stolen session could enumerate the space. The
//! counter must be persisted even when the attempt fails (the use case commits
//! before returning the error), or the lock would never engage.

use crate::identity::value_object::PasswordHash;
use chrono::{DateTime, Duration, Utc};

/// One user's PIN state.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PinState {
    /// The Argon2 digest of the PIN, or `None` if the user has not set one.
    pub hash: Option<PasswordHash>,
    /// Consecutive wrong guesses since the last success or lock.
    pub failed_attempts: i32,
    /// Instant until which verification is refused, if locked.
    pub locked_until: Option<DateTime<Utc>>,
    /// Instant until which a verified reset OTP lets the user choose a new PIN.
    pub reset_authorized_until: Option<DateTime<Utc>>,
}

impl PinState {
    /// Whether the user has a PIN.
    pub fn is_set(&self) -> bool {
        self.hash.is_some()
    }

    /// Whether verification is refused at `now`.
    pub fn is_locked(&self, now: DateTime<Utc>) -> bool {
        self.locked_until.is_some_and(|until| until > now)
    }

    /// Record a wrong guess. On reaching `threshold` the PIN locks until
    /// `now + cooldown` and the counter resets.
    pub fn register_failure(&mut self, now: DateTime<Utc>, threshold: i32, cooldown: Duration) {
        self.failed_attempts += 1;
        if self.failed_attempts >= threshold {
            self.locked_until = Some(now + cooldown);
            self.failed_attempts = 0;
        }
    }

    /// Clear the counter and any lock after a correct PIN.
    pub fn register_success(&mut self) {
        self.failed_attempts = 0;
        self.locked_until = None;
    }

    /// Open the reset window after a verified reset OTP.
    pub fn authorize_reset(&mut self, now: DateTime<Utc>, ttl: Duration) {
        self.reset_authorized_until = Some(now + ttl);
    }

    /// Whether a reset is currently authorised at `now`.
    pub fn is_reset_authorized(&self, now: DateTime<Utc>) -> bool {
        self.reset_authorized_until.is_some_and(|until| until > now)
    }

    /// Store a new digest. Clears the lockout and consumes the reset window, so
    /// one verified OTP buys exactly one PIN change.
    pub fn set_hash(&mut self, hash: PasswordHash) {
        self.hash = Some(hash);
        self.failed_attempts = 0;
        self.locked_until = None;
        self.reset_authorized_until = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use proptest::prelude::*;

    fn t0() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn set() -> PinState {
        let mut s = PinState::default();
        s.set_hash(PasswordHash::new("$argon2id$v=19$abc".to_string()));
        s
    }

    #[test]
    fn locks_on_the_threshold_attempt_and_resets_the_counter() {
        let mut s = set();
        for _ in 0..4 {
            s.register_failure(t0(), 5, Duration::minutes(15));
            assert!(!s.is_locked(t0()));
        }
        s.register_failure(t0(), 5, Duration::minutes(15));
        assert!(s.is_locked(t0()));
        assert_eq!(s.failed_attempts, 0);
        assert!(s.is_locked(t0() + Duration::minutes(14)));
        assert!(!s.is_locked(t0() + Duration::minutes(15)));
    }

    #[test]
    fn success_clears_counter_and_lock() {
        let mut s = set();
        s.register_failure(t0(), 5, Duration::minutes(15));
        s.register_success();
        assert_eq!(s.failed_attempts, 0);
        assert_eq!(s.locked_until, None);
    }

    #[test]
    fn the_reset_window_expires() {
        let mut s = set();
        assert!(!s.is_reset_authorized(t0()));
        s.authorize_reset(t0(), Duration::minutes(5));
        assert!(s.is_reset_authorized(t0() + Duration::minutes(4)));
        assert!(!s.is_reset_authorized(t0() + Duration::minutes(5)));
    }

    #[test]
    fn setting_a_hash_consumes_the_reset_window_and_clears_the_lock() {
        let mut s = set();
        for _ in 0..5 {
            s.register_failure(t0(), 5, Duration::minutes(15));
        }
        s.authorize_reset(t0(), Duration::minutes(5));
        s.set_hash(PasswordHash::new("$argon2id$v=19$new".to_string()));
        assert!(!s.is_locked(t0()));
        assert!(!s.is_reset_authorized(t0()));
        assert_eq!(s.failed_attempts, 0);
    }

    #[test]
    fn an_unset_state_has_no_pin() {
        assert!(!PinState::default().is_set());
        assert!(set().is_set());
    }

    proptest! {
        /// However many wrong guesses arrive, the counter never reaches the
        /// threshold without a lock being placed (no free extra guesses).
        #[test]
        fn the_counter_never_sits_at_or_above_the_threshold(
            threshold in 1i32..10,
            failures in 0usize..60,
        ) {
            let mut s = set();
            for _ in 0..failures {
                s.register_failure(t0(), threshold, Duration::minutes(15));
                prop_assert!(s.failed_attempts < threshold);
            }
            if failures as i32 >= threshold {
                prop_assert!(s.locked_until.is_some());
            }
        }
    }
}

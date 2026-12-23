//! The outbox retry policy: when to try a failed side effect again, and when to
//! stop trying (P7-12, the policy half).
//!
//! It lives in `app` rather than in the adapter deliberately. How long a payout
//! waits before its next attempt, and how many attempts it gets before a human
//! is paged, are operational decisions someone will want to read and change.
//! Buried in SQL they are neither.
//!
//! Nothing here decides *values*: they come from configuration at boot. This
//! module only decides what to do with them.

use std::num::NonZeroU32;
use std::time::Duration;

use chrono::{DateTime, Utc};

/// What should happen to a message whose delivery attempt just failed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackoffDecision {
    /// Try again at this instant.
    RetryAt(DateTime<Utc>),
    /// Attempts are exhausted. The message is dead: nobody will try again, and
    /// somebody must be told, because an abandoned payout is a customer who
    /// never got their money.
    Dead,
}

/// Exponential backoff with a ceiling and a give-up point.
#[derive(Debug, Clone, Copy)]
pub struct OutboxBackoff {
    base: Duration,
    max: Duration,
    max_attempts: NonZeroU32,
}

impl OutboxBackoff {
    /// Build a policy from configured values.
    ///
    /// Infallible by construction: `NonZeroU32` rules out a zero delay (which
    /// would spin) and zero attempts (which would kill every message on its
    /// first failure). If `max_seconds` is below `base_seconds`, every wait is
    /// `max_seconds` — the ceiling wins, which is the only reading of "cap"
    /// that does not surprise.
    pub fn new(
        base_seconds: NonZeroU32,
        max_seconds: NonZeroU32,
        max_attempts: NonZeroU32,
    ) -> Self {
        Self {
            base: Duration::from_secs(u64::from(base_seconds.get())),
            max: Duration::from_secs(u64::from(max_seconds.get())),
            max_attempts,
        }
    }

    /// Decide what to do after `attempts` failures.
    ///
    /// `attempts` is the count *including* the one that just failed, which is
    /// what the outbox row holds after the adapter increments it.
    pub fn decide(&self, attempts: u32, now: DateTime<Utc>) -> BackoffDecision {
        if attempts >= self.max_attempts.get() {
            return BackoffDecision::Dead;
        }

        BackoffDecision::RetryAt(now + self.delay_after(attempts))
    }

    /// The wait after `attempts` failures: `base × 2^(attempts−1)`, capped.
    ///
    /// Saturating rather than wrapping: a large attempt count must produce the
    /// ceiling, never a tiny delay from an overflowed shift. That arithmetic
    /// mistake would turn a backoff into a hot loop against a payment provider.
    fn delay_after(&self, attempts: u32) -> Duration {
        let exponent = attempts.saturating_sub(1).min(31);
        let multiplier = 1u32 << exponent;
        self.base.saturating_mul(multiplier).min(self.max)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn nz(value: u32) -> NonZeroU32 {
        NonZeroU32::new(value).expect("test constant is non-zero")
    }

    fn now() -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 8, 9, 12, 0, 0)
            .single()
            .expect("fixed test instant is unambiguous")
    }

    fn policy() -> OutboxBackoff {
        OutboxBackoff::new(nz(2), nz(60), nz(5))
    }

    #[test]
    fn the_delay_doubles_with_each_attempt() {
        assert_eq!(policy().delay_after(1), Duration::from_secs(2));
        assert_eq!(policy().delay_after(2), Duration::from_secs(4));
        assert_eq!(policy().delay_after(3), Duration::from_secs(8));
    }

    #[test]
    fn the_delay_is_capped() {
        assert_eq!(policy().delay_after(20), Duration::from_secs(60));
        // The cap must hold at an attempt count large enough to overflow a
        // naive shift; a wrapped multiplier here would mean hammering the
        // provider instead of backing off.
        assert_eq!(policy().delay_after(u32::MAX), Duration::from_secs(60));
    }

    #[test]
    fn a_message_dies_once_its_attempts_are_exhausted() {
        assert_eq!(policy().decide(5, now()), BackoffDecision::Dead);
        assert_eq!(policy().decide(6, now()), BackoffDecision::Dead);
    }

    #[test]
    fn a_message_with_attempts_left_is_rescheduled() {
        let decision = policy().decide(1, now());
        assert_eq!(
            decision,
            BackoffDecision::RetryAt(now() + Duration::from_secs(2))
        );
    }

    #[test]
    fn the_ceiling_wins_when_it_is_below_the_base() {
        let inverted = OutboxBackoff::new(nz(60), nz(5), nz(3));
        assert_eq!(inverted.delay_after(1), Duration::from_secs(5));
    }

    #[test]
    fn the_schedule_never_goes_backwards() {
        let policy = policy();
        let mut previous = Duration::ZERO;
        for attempts in 1..40 {
            let delay = policy.delay_after(attempts);
            assert!(
                delay >= previous,
                "delay went backwards at attempt {attempts}: {delay:?} < {previous:?}"
            );
            previous = delay;
        }
    }
}

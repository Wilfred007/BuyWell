//! A controllable [`TestClock`] for deterministic tests (feature
//! `test-support`, and always within this crate's own tests).

use std::sync::Mutex;

use chrono::{DateTime, Duration, Utc};

use crate::time::clock::Clock;

/// A clock frozen at a chosen instant that moves only when told to.
///
/// It never advances on its own, so a test controls exactly what "now" is —
/// letting token expiry, backoff windows, and idempotency TTLs be asserted
/// precisely.
#[derive(Debug)]
pub struct TestClock {
    now: Mutex<DateTime<Utc>>,
}

impl TestClock {
    /// Create a clock frozen at `start`.
    pub fn new(start: DateTime<Utc>) -> Self {
        Self {
            now: Mutex::new(start),
        }
    }

    /// Move the clock forward (or backward, for a negative delta) by `delta`.
    pub fn advance(&self, delta: Duration) {
        // SAFETY: the mutex is only poisoned if a thread panicked while holding
        // it; in a single-purpose test clock that is itself a test failure.
        let mut now = self.now.lock().expect("test clock mutex poisoned");
        *now += delta;
    }

    /// Set the clock to an absolute instant.
    pub fn set(&self, instant: DateTime<Utc>) {
        let mut now = self.now.lock().expect("test clock mutex poisoned");
        *now = instant;
    }
}

impl Clock for TestClock {
    fn now(&self) -> DateTime<Utc> {
        *self.now.lock().expect("test clock mutex poisoned")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn instant() -> DateTime<Utc> {
        DateTime::from_timestamp(1_700_000_000, 0).unwrap()
    }

    #[test]
    fn is_frozen_until_advanced() {
        let clock = TestClock::new(instant());
        assert_eq!(clock.now(), instant());
        assert_eq!(clock.now(), instant());
    }

    #[test]
    fn advance_moves_the_clock_forward() {
        let clock = TestClock::new(instant());
        clock.advance(Duration::seconds(90));
        assert_eq!(clock.now(), instant() + Duration::seconds(90));
    }

    #[test]
    fn set_jumps_to_an_absolute_instant() {
        let clock = TestClock::new(instant());
        let target = instant() + Duration::days(3);
        clock.set(target);
        assert_eq!(clock.now(), target);
    }

    #[test]
    fn is_usable_behind_a_dyn_clock() {
        let clock: Arc<dyn Clock> = Arc::new(TestClock::new(instant()));
        assert_eq!(clock.now(), instant());
    }
}

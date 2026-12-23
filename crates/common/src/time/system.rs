//! The production [`SystemClock`] backed by the real wall clock.

use chrono::{DateTime, Utc};

use crate::time::clock::Clock;

/// The production clock: reads the real system time via [`Utc::now`].
///
/// This is the one sanctioned place `Utc::now` is called;
/// everywhere else takes a [`Clock`].
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> DateTime<Utc> {
        Utc::now()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn now_does_not_go_backwards() {
        let clock = SystemClock;
        let first = clock.now();
        let second = clock.now();
        assert!(second >= first);
    }
}

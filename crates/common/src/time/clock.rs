//! The [`Clock`] port: an injectable source of the current time.

use chrono::{DateTime, Utc};

/// An injectable source of the current wall-clock time.
///
/// Domain and application code depends on `Clock` rather than calling
/// [`Utc::now`] directly, so time-dependent behaviour is deterministic under
/// test. Inject as `Arc<dyn Clock>`: production wiring supplies
/// [`SystemClock`](crate::time::system::SystemClock), tests supply
/// [`TestClock`](crate::time::test::TestClock).
pub trait Clock: Send + Sync {
    /// The current instant, in UTC.
    fn now(&self) -> DateTime<Utc>;
}

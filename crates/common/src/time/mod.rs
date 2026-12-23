//! Injectable time. Domain and application code takes a `Clock` rather than
//! calling `Utc::now()` directly, so behaviour is deterministic under test.

pub mod clock;
pub mod system;

pub use clock::Clock;
pub use system::SystemClock;

// Available to downstream crates' tests via the `test-support` feature, and
// always compiled within this crate's own tests.
#[cfg(any(test, feature = "test-support"))]
pub mod test;

#[cfg(feature = "test-support")]
pub use test::TestClock;

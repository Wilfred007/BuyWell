//! The wallet bounded context: the double-entry ledger, balances, and the
//! money-movement domain services. This is the correctness core of the system.

pub mod entity;
pub mod event;
pub mod invariant;
pub mod port;
pub mod service;
pub mod value_object;

/// An in-memory ledger used by this crate's property tests, and by `app` tests
/// through the default-off `test-support` feature. Never in a release build.
#[cfg(any(test, feature = "test-support"))]
pub mod test_support;

// The property suite lives inside the crate rather than under `tests/` because
// it needs `test_support`, and an integration test cannot enable its own crate's
// feature.
#[cfg(test)]
mod proptests;

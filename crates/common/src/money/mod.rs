//! Money and currency primitives: the `Money` amount, `Currency`, rounding,
//! and money errors.
//!
//! Money is a `rust_decimal::Decimal` paired with a `Currency`; never use `f64`
//! for a monetary value. Implementations land in the
//! money-foundation phase.

pub mod amount;
pub mod currency;
pub mod error;
pub mod rounding;

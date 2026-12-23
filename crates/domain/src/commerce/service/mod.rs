//! Commerce domain services: pure functions with no I/O, used by the
//! `PlaceOrder` use case before an `Order` entity exists to hang a method on.
//!
//! The platform-fee-from-a-rate computation (spec §3's `service/pricing.rs`)
//! deliberately does **not** live here. `domain` never imports `rust_decimal`
//! as a shipped dependency — every `Money` arithmetic path in this crate is
//! `Add`/`Sub`/`Money::multiply_by_quantity`, none of which need a raw
//! `Decimal` in hand — and a percentage rate is exactly that kind of raw
//! `Decimal`. It belongs in `app`, one layer up, where
//! `crates/app/src/wallet/pay_from_wallet.rs`'s own module doc already
//! establishes the precedent: "the fee is an amount, never a rate... the
//! commerce phase decides where that number comes from." `app`'s `PlaceOrder`
//! use case reads the rate from config and produces `Money` before calling
//! into anything here.

pub mod order_total;

pub use order_total::compute_total;

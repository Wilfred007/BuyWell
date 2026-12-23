//! Errors raised by [`Money`](crate::money::amount::Money) operations.
//!
//! These are structured variants, never `String` payloads, so callers can match
//! and act. `MoneyError` lives in `common`; higher layers map it
//! into their own error enums (e.g. `DomainError::CurrencyMismatch`).

use crate::money::currency::{Currency, UnknownCurrency};

/// The maximum number of decimal places a [`Money`](crate::money::amount::Money)
/// amount may carry. Four decimal places matches the `NUMERIC(20,4)` money
/// columns in Postgres.
pub const MAX_MONEY_SCALE: u32 = 4;

/// Something went wrong constructing or combining money amounts.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MoneyError {
    /// An amount carried more than [`MAX_MONEY_SCALE`] decimal places. The
    /// caller must round explicitly (via a
    /// [`RoundingPolicy`](crate::money::rounding::RoundingPolicy)) rather than
    /// have precision silently dropped.
    #[error("money scale {scale} exceeds the maximum of {max} decimal places")]
    ScaleTooLarge {
        /// The offending scale.
        scale: u32,
        /// The maximum permitted scale ([`MAX_MONEY_SCALE`]).
        max: u32,
    },

    /// Two amounts in different currencies were combined without an explicit
    /// conversion.
    #[error("currency mismatch: {left} vs {right}")]
    CurrencyMismatch {
        /// The left-hand currency.
        left: Currency,
        /// The right-hand currency.
        right: Currency,
    },

    /// Division of a money amount by zero.
    #[error("division of money by zero")]
    DivideByZero,
}

/// Failure to parse a [`Money`](crate::money::amount::Money) from its
/// `"<amount> <currency>"` string form (e.g. `"5000.00 NGN"`).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum MoneyParseError {
    /// The string was not exactly an amount and a currency code separated by
    /// whitespace.
    #[error("expected '<amount> <currency>', got {0:?}")]
    Malformed(String),

    /// The amount portion was not a valid decimal.
    #[error("invalid amount: {0}")]
    Amount(String),

    /// The currency portion was not a recognised ISO 4217 code.
    #[error(transparent)]
    Currency(#[from] UnknownCurrency),

    /// The parsed amount was not a valid [`Money`], e.g. too many decimal places.
    #[error(transparent)]
    Money(#[from] MoneyError),
}

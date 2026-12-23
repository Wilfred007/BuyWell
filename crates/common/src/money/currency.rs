//! The [`Currency`] value object (ISO 4217) and its minor-unit scale.
//!
//! A [`Money`](crate::money::amount::Money) amount is always paired with a
//! `Currency`; the two are never separated. The number of minor units per major
//! unit is a **method on the currency**, not a hardcoded `100`, so a
//! zero-decimal or three-decimal currency added later behaves correctly without
//! hunting for magic numbers.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// A supported ISO 4217 currency.
///
/// Loyalty points are **not** a currency and never appear here — they are a
/// separate unit with an explicit, rate-documented conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Currency {
    /// Nigerian naira. Minor unit: kobo (1/100 naira).
    #[serde(rename = "NGN")]
    Ngn,
    /// United States dollar. Minor unit: cent (1/100 dollar).
    #[serde(rename = "USD")]
    Usd,
}

impl Currency {
    /// The ISO 4217 alphabetic code, e.g. `"NGN"`.
    pub const fn code(self) -> &'static str {
        match self {
            Currency::Ngn => "NGN",
            Currency::Usd => "USD",
        }
    }

    /// The number of minor units in one major unit — `100` for naira (kobo) and
    /// dollars (cents). This is the value that used to be hardcoded as `100` at
    /// the three truncating `(x * 100.0) as i64` sites.
    pub const fn minor_units(self) -> u32 {
        match self {
            Currency::Ngn | Currency::Usd => 100,
        }
    }
}

impl fmt::Display for Currency {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

/// Error returned when a string is not a recognised ISO 4217 code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("unknown currency code: {0}")]
pub struct UnknownCurrency(pub String);

impl FromStr for Currency {
    type Err = UnknownCurrency;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "NGN" => Ok(Currency::Ngn),
            "USD" => Ok(Currency::Usd),
            other => Err(UnknownCurrency(other.to_owned())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn minor_units_is_one_hundred_for_supported_currencies() {
        assert_eq!(Currency::Ngn.minor_units(), 100);
        assert_eq!(Currency::Usd.minor_units(), 100);
    }

    #[test]
    fn code_returns_iso_alpha() {
        assert_eq!(Currency::Ngn.code(), "NGN");
        assert_eq!(Currency::Usd.code(), "USD");
    }

    #[test]
    fn display_is_the_code() {
        assert_eq!(Currency::Ngn.to_string(), "NGN");
    }

    #[test]
    fn parses_exact_uppercase_code() {
        assert_eq!("NGN".parse::<Currency>().unwrap(), Currency::Ngn);
        assert_eq!("USD".parse::<Currency>().unwrap(), Currency::Usd);
    }

    #[test]
    fn rejects_unknown_or_miscased_code() {
        assert!("ngn".parse::<Currency>().is_err());
        assert!("XXX".parse::<Currency>().is_err());
        assert_eq!(
            "XXX".parse::<Currency>().unwrap_err(),
            UnknownCurrency("XXX".to_owned())
        );
    }

    #[test]
    fn serialises_as_the_iso_string() {
        assert_eq!(serde_json::to_string(&Currency::Ngn).unwrap(), "\"NGN\"");
        let back: Currency = serde_json::from_str("\"NGN\"").unwrap();
        assert_eq!(back, Currency::Ngn);
    }
}

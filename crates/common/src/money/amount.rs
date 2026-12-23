//! The [`Money`] value object: a [`Decimal`] amount paired with a [`Currency`].
//!
//! `Money` is the only monetary type in the codebase. `f64`/`f32` are never used
//! for money — not in a field, a signature, an intermediate, or a test fixture
//!. There is deliberately **no** `From<f64>` and no `Into<f64>`.
//!
//! Amounts carry at most [`MAX_MONEY_SCALE`] decimal places, matching the
//! `NUMERIC(20,4)` money columns. `Money` itself permits negative amounts — a
//! ledger has debit and credit legs — while "a user wallet may not go negative"
//! is a *domain* invariant enforced in the `domain` crate, not here.

use std::fmt;
use std::ops::{Add, Div, Mul, Sub};
use std::str::FromStr;

use rust_decimal::prelude::ToPrimitive;
use rust_decimal::{Decimal, RoundingStrategy};
use serde::{de, Deserialize, Deserializer, Serialize, Serializer};

use crate::money::currency::Currency;
use crate::money::error::{MoneyError, MoneyParseError, MAX_MONEY_SCALE};

/// A monetary amount in a specific [`Currency`].
///
/// Construct with [`Money::new`], which rejects an amount with more than
/// [`MAX_MONEY_SCALE`] decimal places. Arithmetic returns [`Result`] so a
/// currency mismatch or an over-precise result cannot be ignored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Money {
    amount: Decimal,
    currency: Currency,
}

impl Money {
    /// Create a money amount, rejecting more than [`MAX_MONEY_SCALE`] decimal
    /// places.
    ///
    /// # Errors
    ///
    /// [`MoneyError::ScaleTooLarge`] if `amount.scale() > MAX_MONEY_SCALE`. The
    /// caller must round explicitly rather than have precision dropped silently.
    pub fn new(amount: Decimal, currency: Currency) -> Result<Self, MoneyError> {
        let scale = amount.scale();
        if scale > MAX_MONEY_SCALE {
            return Err(MoneyError::ScaleTooLarge {
                scale,
                max: MAX_MONEY_SCALE,
            });
        }
        Ok(Money { amount, currency })
    }

    /// The zero amount in `currency`.
    pub fn zero(currency: Currency) -> Self {
        Money {
            amount: Decimal::ZERO,
            currency,
        }
    }

    /// The decimal amount, without its currency.
    pub fn amount(&self) -> Decimal {
        self.amount
    }

    /// The currency this amount is denominated in.
    pub fn currency(&self) -> Currency {
        self.currency
    }

    /// Whether the amount is exactly zero.
    pub fn is_zero(&self) -> bool {
        self.amount.is_zero()
    }

    /// Whether the amount is strictly less than zero.
    pub fn is_negative(&self) -> bool {
        self.amount < Decimal::ZERO
    }

    /// Convert to whole minor units (kobo/cents), rounding half-up (away from
    /// zero at the midpoint).
    ///
    /// This is the sanctioned replacement for the historical truncating
    /// `(x * 100.0) as i64` pattern: it scales by the currency's
    /// [`minor_units`](Currency::minor_units) and rounds with
    /// [`RoundingStrategy::MidpointAwayFromZero`], so ₦10.005 becomes 1001 kobo,
    /// not 1000.
    pub fn to_minor_units(&self) -> i64 {
        let factor = Decimal::from(self.currency.minor_units());
        let rounded = (self.amount * factor)
            .round_dp_with_strategy(0, RoundingStrategy::MidpointAwayFromZero);
        // SAFETY: an amount whose minor units overflow i64 (~9.2e16 kobo, about
        // ₦920 trillion) is not a real balance this system will hold; its
        // appearance would be a construction bug, not a runtime input.
        rounded
            .to_i64()
            .expect("money amount fits in i64 minor units")
    }

    /// Reconstruct an amount from whole minor units (kobo/cents) — for example
    /// an integer amount received from a payment provider, which quotes in kobo.
    ///
    /// The inverse of [`to_minor_units`](Money::to_minor_units) for any integer
    /// input: `from_minor_units(k, c).to_minor_units() == k`.
    pub fn from_minor_units(minor: i64, currency: Currency) -> Self {
        let scale = currency.minor_units().ilog10();
        Money {
            amount: Decimal::from_i128_with_scale(minor as i128, scale),
            currency,
        }
    }
}

impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.amount, self.currency)
    }
}

impl Add for Money {
    type Output = Result<Money, MoneyError>;

    /// Add two amounts. Returns [`MoneyError::CurrencyMismatch`] if the
    /// currencies differ.
    fn add(self, rhs: Money) -> Self::Output {
        if self.currency != rhs.currency {
            return Err(MoneyError::CurrencyMismatch {
                left: self.currency,
                right: rhs.currency,
            });
        }
        Money::new(self.amount + rhs.amount, self.currency)
    }
}

impl Sub for Money {
    type Output = Result<Money, MoneyError>;

    /// Subtract `rhs` from `self`. Returns [`MoneyError::CurrencyMismatch`] if
    /// the currencies differ. The result may be negative.
    fn sub(self, rhs: Money) -> Self::Output {
        if self.currency != rhs.currency {
            return Err(MoneyError::CurrencyMismatch {
                left: self.currency,
                right: rhs.currency,
            });
        }
        Money::new(self.amount - rhs.amount, self.currency)
    }
}

impl Mul<Decimal> for Money {
    type Output = Result<Money, MoneyError>;

    /// Scale an amount by a plain [`Decimal`] (e.g. a fee rate). Money is never
    /// multiplied by money. Returns [`MoneyError::ScaleTooLarge`] if the product
    /// needs more than [`MAX_MONEY_SCALE`] decimal places — round explicitly.
    fn mul(self, rhs: Decimal) -> Self::Output {
        Money::new((self.amount * rhs).normalize(), self.currency)
    }
}

impl Money {
    /// Scale an amount by a plain integer quantity (a line-item count, never
    /// a fee rate — that stays `Decimal`-typed and goes through `Mul<Decimal>`
    /// above). Exists so a caller that only ever has a `u32` quantity in hand
    /// (`domain`, which deliberately never imports `rust_decimal` as a
    /// shipped dependency — every `Money` arithmetic path there is
    /// `Add`/`Sub`/this) never needs to construct a `Decimal` itself just to
    /// multiply by a count.
    ///
    /// # Errors
    /// [`MoneyError::ScaleTooLarge`] if the product needs more than
    /// [`MAX_MONEY_SCALE`] decimal places (`quantity` being an integer, this
    /// only happens if `self` itself somehow already exceeded the scale,
    /// which `Money::new` already prevents at construction).
    pub fn multiply_by_quantity(self, quantity: u32) -> Result<Money, MoneyError> {
        self * Decimal::from(quantity)
    }
}

impl Div<Decimal> for Money {
    type Output = Result<Money, MoneyError>;

    /// Divide an amount by a plain [`Decimal`]. Returns
    /// [`MoneyError::DivideByZero`] on a zero divisor, or
    /// [`MoneyError::ScaleTooLarge`] if the quotient does not terminate within
    /// [`MAX_MONEY_SCALE`] places — use a
    /// [`RoundingPolicy`](crate::money::rounding::RoundingPolicy) split instead.
    fn div(self, rhs: Decimal) -> Self::Output {
        if rhs.is_zero() {
            return Err(MoneyError::DivideByZero);
        }
        Money::new((self.amount / rhs).normalize(), self.currency)
    }
}

impl FromStr for Money {
    type Err = MoneyParseError;

    /// Parse the `"<amount> <currency>"` form produced by [`Display`], e.g.
    /// `"5000.00 NGN"`.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let mut parts = s.split_whitespace();
        let amount = parts
            .next()
            .ok_or_else(|| MoneyParseError::Malformed(s.to_owned()))?;
        let code = parts
            .next()
            .ok_or_else(|| MoneyParseError::Malformed(s.to_owned()))?;
        if parts.next().is_some() {
            return Err(MoneyParseError::Malformed(s.to_owned()));
        }
        let amount =
            Decimal::from_str(amount).map_err(|e| MoneyParseError::Amount(e.to_string()))?;
        let currency = code.parse::<Currency>()?;
        Ok(Money::new(amount, currency)?)
    }
}

impl Serialize for Money {
    /// Serialise as a JSON **string** (`"5000.00 NGN"`), never a number. JSON
    /// numbers are IEEE-754 doubles in most clients, which is exactly the
    /// precision loss `Money` exists to prevent.
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for Money {
    /// Deserialise from the string form, rejecting a JSON number with a clear
    /// error rather than silently accepting a lossy double.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct MoneyVisitor;

        impl de::Visitor<'_> for MoneyVisitor {
            type Value = Money;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a money amount as a string, e.g. \"5000.00 NGN\"")
            }

            fn visit_str<E: de::Error>(self, v: &str) -> Result<Money, E> {
                v.parse().map_err(de::Error::custom)
            }
        }

        deserializer.deserialize_str(MoneyVisitor)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::dec;

    #[test]
    fn new_rejects_scale_over_four() {
        let err = Money::new(dec!(1.23456), Currency::Ngn).unwrap_err();
        assert_eq!(err, MoneyError::ScaleTooLarge { scale: 5, max: 4 });
    }

    #[test]
    fn new_accepts_scale_up_to_four() {
        assert!(Money::new(dec!(1.2345), Currency::Ngn).is_ok());
        assert!(Money::new(dec!(1.00), Currency::Ngn).is_ok());
    }

    #[test]
    fn accessors_return_amount_and_currency() {
        let m = Money::new(dec!(5000.00), Currency::Ngn).unwrap();
        assert_eq!(m.amount(), dec!(5000.00));
        assert_eq!(m.currency(), Currency::Ngn);
    }

    #[test]
    fn zero_is_zero() {
        let z = Money::zero(Currency::Ngn);
        assert!(z.is_zero());
        assert_eq!(z.amount(), Decimal::ZERO);
    }

    #[test]
    fn display_is_amount_then_code() {
        let m = Money::new(dec!(5000.00), Currency::Ngn).unwrap();
        assert_eq!(m.to_string(), "5000.00 NGN");
    }

    #[test]
    fn add_same_currency_sums() {
        let a = Money::new(dec!(10.00), Currency::Ngn).unwrap();
        let b = Money::new(dec!(5.50), Currency::Ngn).unwrap();
        assert_eq!(
            (a + b).unwrap(),
            Money::new(dec!(15.50), Currency::Ngn).unwrap()
        );
    }

    #[test]
    fn add_across_currencies_errs() {
        let a = Money::new(dec!(10.00), Currency::Ngn).unwrap();
        let b = Money::new(dec!(10.00), Currency::Usd).unwrap();
        assert_eq!(
            (a + b).unwrap_err(),
            MoneyError::CurrencyMismatch {
                left: Currency::Ngn,
                right: Currency::Usd
            }
        );
    }

    #[test]
    fn sub_may_go_negative() {
        let a = Money::new(dec!(5.00), Currency::Ngn).unwrap();
        let b = Money::new(dec!(10.00), Currency::Ngn).unwrap();
        let r = (a - b).unwrap();
        assert!(r.is_negative());
        assert_eq!(r.amount(), dec!(-5.00));
    }

    #[test]
    fn mul_by_decimal_scales() {
        let a = Money::new(dec!(10.00), Currency::Ngn).unwrap();
        assert_eq!((a * dec!(3)).unwrap().amount(), dec!(30));
    }

    #[test]
    fn mul_producing_over_precision_errs() {
        let a = Money::new(dec!(1.00), Currency::Ngn).unwrap();
        // 1.00 * 0.00001 = 0.00001 → scale 5, over the limit.
        assert_eq!(
            (a * dec!(0.00001)).unwrap_err(),
            MoneyError::ScaleTooLarge { scale: 5, max: 4 }
        );
    }

    #[test]
    fn multiply_by_quantity_scales_by_a_plain_integer() {
        let unit_price = Money::new(dec!(1250.50), Currency::Ngn).unwrap();
        assert_eq!(
            unit_price.multiply_by_quantity(3).unwrap().amount(),
            dec!(3751.50)
        );
    }

    #[test]
    fn multiply_by_quantity_of_zero_is_zero() {
        let unit_price = Money::new(dec!(1250.50), Currency::Ngn).unwrap();
        assert!(unit_price.multiply_by_quantity(0).unwrap().is_zero());
    }

    #[test]
    fn div_by_decimal() {
        let a = Money::new(dec!(10.00), Currency::Ngn).unwrap();
        assert_eq!((a / dec!(2)).unwrap().amount(), dec!(5));
    }

    #[test]
    fn div_by_zero_errs() {
        let a = Money::new(dec!(10.00), Currency::Ngn).unwrap();
        assert_eq!((a / dec!(0)).unwrap_err(), MoneyError::DivideByZero);
    }

    #[test]
    fn serialises_as_a_string() {
        let m = Money::new(dec!(5000.00), Currency::Ngn).unwrap();
        assert_eq!(serde_json::to_string(&m).unwrap(), "\"5000.00 NGN\"");
    }

    #[test]
    fn deserialises_from_a_string() {
        let m: Money = serde_json::from_str("\"5000.00 NGN\"").unwrap();
        assert_eq!(m, Money::new(dec!(5000.00), Currency::Ngn).unwrap());
    }

    #[test]
    fn deserialise_rejects_a_json_number() {
        assert!(serde_json::from_str::<Money>("5000.00").is_err());
        assert!(serde_json::from_str::<Money>("5000").is_err());
    }

    #[test]
    fn parse_round_trips_with_display() {
        let m = Money::new(dec!(1234.5678), Currency::Usd).unwrap();
        assert_eq!(m.to_string().parse::<Money>().unwrap(), m);
    }

    #[test]
    fn parse_rejects_malformed_input() {
        assert!("5000.00".parse::<Money>().is_err()); // missing currency
        assert!("5000.00 NGN extra".parse::<Money>().is_err()); // trailing junk
        assert!("abc NGN".parse::<Money>().is_err()); // bad amount
        assert!("5000.00 XXX".parse::<Money>().is_err()); // unknown currency
        assert!("5000.00000 NGN".parse::<Money>().is_err()); // scale > 4
    }

    #[test]
    fn to_minor_units_scales_by_hundred() {
        let m = Money::new(dec!(5000.00), Currency::Ngn).unwrap();
        assert_eq!(m.to_minor_units(), 500_000);
    }

    #[test]
    fn from_minor_units_is_the_inverse_for_integers() {
        let m = Money::from_minor_units(500_000, Currency::Ngn);
        assert_eq!(m.amount(), dec!(5000.00));
        for k in [-123_456_i64, -1, 0, 1, 99, 100, 500_000] {
            assert_eq!(
                Money::from_minor_units(k, Currency::Ngn).to_minor_units(),
                k
            );
        }
    }

    #[test]
    fn to_minor_units_rounds_half_up_away_from_zero() {
        // 10.005 * 100 = 1000.5 → 1001 (half rounds away from zero).
        let m = Money::new(dec!(10.005), Currency::Ngn).unwrap();
        assert_eq!(m.to_minor_units(), 1001);

        let n = Money::new(dec!(-10.005), Currency::Ngn).unwrap();
        assert_eq!(n.to_minor_units(), -1001);
    }
}

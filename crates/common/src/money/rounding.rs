//! Rounding policy and the largest-remainder split for dividing money without
//! losing or inventing minor units.
//!
//! Splitting is the operation that historically leaked or created money: naive
//! `total / n` leaves a remainder that either vanishes or is double-counted.
//! [`split_evenly`] instead distributes the indivisible remainder one unit at a
//! time, so the shares always sum back to exactly the total.
//!
//! The split works at the smallest representable money unit
//! ([`MAX_MONEY_SCALE`] decimal places), so it conserves *any* [`Money`] exactly
//! — including sub-kobo ledger amounts — not merely whole-kobo values.
//!
//! Note: only the *even* split is provided here. Weighted splits (revenue share,
//! fee apportionment) carry a business policy about who bears the rounding
//! remainder; those are defined per use case in their own phases, not inferred
//! as a shared default.

use std::num::NonZeroU32;

use rust_decimal::prelude::ToPrimitive;
use rust_decimal::{Decimal, RoundingStrategy};

use crate::money::amount::Money;
use crate::money::error::MAX_MONEY_SCALE;

/// How a decimal amount is rounded to a target number of decimal places.
///
/// Only the project-sanctioned strategy is offered: half-up, meaning the
/// midpoint rounds *away from zero*. Other strategies are added
/// when a concrete use case justifies one, never speculatively.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RoundingPolicy {
    /// Round half away from zero: `2.5 → 3`, `-2.5 → -3`.
    HalfUp,
}

impl RoundingPolicy {
    /// The underlying [`RoundingStrategy`] this policy maps to.
    const fn strategy(self) -> RoundingStrategy {
        match self {
            RoundingPolicy::HalfUp => RoundingStrategy::MidpointAwayFromZero,
        }
    }

    /// Round `value` to `dp` decimal places under this policy.
    pub fn round(self, value: Decimal, dp: u32) -> Decimal {
        value.round_dp_with_strategy(dp, self.strategy())
    }
}

/// Split `total` into `parts` amounts that sum to exactly `total`.
///
/// The remainder that does not divide evenly is distributed one minor-most unit
/// (10⁻⁴) at a time to the earliest shares, so the shares are as equal as the
/// currency allows and their sum is exactly `total` — never a kobo more or less.
///
/// # Examples
///
/// Splitting ₦100.00 three ways yields ₦33.3334, ₦33.3333, ₦33.3333, summing to
/// exactly ₦100.00.
pub fn split_evenly(total: Money, parts: NonZeroU32) -> Vec<Money> {
    let n = i128::from(parts.get());
    let factor = Decimal::from(10_i64.pow(MAX_MONEY_SCALE));
    // `total.amount()` carries at most MAX_MONEY_SCALE places, so scaling by
    // 10^MAX_MONEY_SCALE yields an integer-valued decimal that fits in i128 for
    // any realistic balance.
    let total_units = (total.amount() * factor)
        .to_i128()
        .expect("a 4-dp money amount scaled by 10^4 fits in i128");

    // Euclidean division keeps the remainder in 0..n even for a negative total,
    // so exactly `extra` shares receive one additional 10⁻⁴ unit and the shares
    // sum back to `total_units` precisely.
    let base = total_units.div_euclid(n);
    let extra = total_units.rem_euclid(n);
    let currency = total.currency();

    (0..n)
        .map(|i| {
            let units = if i < extra { base + 1 } else { base };
            let amount = Decimal::from_i128_with_scale(units, MAX_MONEY_SCALE);
            // SAFETY: `amount` has exactly MAX_MONEY_SCALE decimal places, which
            // is within the bound `Money::new` enforces.
            Money::new(amount, currency).expect("share scale is within bounds")
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::money::currency::Currency;
    use rust_decimal::dec;

    fn ngn(d: Decimal) -> Money {
        Money::new(d, Currency::Ngn).unwrap()
    }

    fn parts(n: u32) -> NonZeroU32 {
        NonZeroU32::new(n).unwrap()
    }

    fn sum(shares: &[Money]) -> Money {
        shares
            .iter()
            .copied()
            .reduce(|acc, m| (acc + m).unwrap())
            .unwrap()
    }

    #[test]
    fn half_up_rounds_midpoint_away_from_zero() {
        assert_eq!(RoundingPolicy::HalfUp.round(dec!(2.5), 0), dec!(3));
        assert_eq!(RoundingPolicy::HalfUp.round(dec!(-2.5), 0), dec!(-3));
        assert_eq!(RoundingPolicy::HalfUp.round(dec!(2.4), 0), dec!(2));
        assert_eq!(RoundingPolicy::HalfUp.round(dec!(2.345), 2), dec!(2.35));
        assert_eq!(RoundingPolicy::HalfUp.round(dec!(2.344), 2), dec!(2.34));
    }

    #[test]
    fn split_one_hundred_three_ways_conserves_and_is_fair() {
        let shares = split_evenly(ngn(dec!(100.00)), parts(3));
        assert_eq!(shares.len(), 3);
        assert_eq!(shares[0].amount(), dec!(33.3334));
        assert_eq!(shares[1].amount(), dec!(33.3333));
        assert_eq!(shares[2].amount(), dec!(33.3333));
        assert_eq!(sum(&shares), ngn(dec!(100.00)));
    }

    #[test]
    fn split_into_one_returns_the_whole() {
        let shares = split_evenly(ngn(dec!(10.00)), parts(1));
        assert_eq!(shares, vec![ngn(dec!(10.00))]);
    }

    #[test]
    fn split_that_divides_evenly_has_no_remainder() {
        let shares = split_evenly(ngn(dec!(9.00)), parts(3));
        assert_eq!(shares, vec![ngn(dec!(3)), ngn(dec!(3)), ngn(dec!(3))]);
        assert_eq!(sum(&shares), ngn(dec!(9.00)));
    }

    #[test]
    fn split_of_negative_total_conserves() {
        let shares = split_evenly(ngn(dec!(-10.00)), parts(3));
        assert_eq!(sum(&shares), ngn(dec!(-10.00)));
    }

    #[test]
    fn split_preserves_currency() {
        let shares = split_evenly(Money::new(dec!(7.00), Currency::Usd).unwrap(), parts(4));
        assert!(shares.iter().all(|s| s.currency() == Currency::Usd));
        assert_eq!(sum(&shares), Money::new(dec!(7.00), Currency::Usd).unwrap());
    }
}

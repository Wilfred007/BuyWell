//! Property tests for the money primitives.
//!
//! These check the invariants that matter for a ledger — money is conserved,
//! addition behaves algebraically, minor-unit conversion round-trips, currencies
//! never silently mix, and the scale bound always holds — across a wide range of
//! generated inputs rather than a handful of hand-picked examples.

use std::num::NonZeroU32;

use kudicall_common::{split_evenly, Currency, Money, MAX_MONEY_SCALE};
use proptest::prelude::*;
use rust_decimal::Decimal;

prop_compose! {
    /// A valid `Money` in `currency`, with a bounded magnitude (up to ~10^12
    /// major units) and a scale within the permitted range.
    fn arb_money(currency: Currency)
        (mantissa in -1_000_000_000_000_i64..=1_000_000_000_000_i64,
         scale in 0_u32..=MAX_MONEY_SCALE)
        -> Money
    {
        Money::new(Decimal::new(mantissa, scale), currency)
            .expect("scale is within bounds by construction")
    }
}

fn sum(shares: &[Money]) -> Money {
    shares
        .iter()
        .copied()
        .reduce(|acc, m| (acc + m).expect("shares share a currency"))
        .expect("split always yields at least one share")
}

proptest! {
    #[test]
    fn addition_is_commutative(
        a in arb_money(Currency::Ngn),
        b in arb_money(Currency::Ngn),
    ) {
        prop_assert_eq!((a + b).unwrap(), (b + a).unwrap());
    }

    #[test]
    fn addition_is_associative(
        a in arb_money(Currency::Ngn),
        b in arb_money(Currency::Ngn),
        c in arb_money(Currency::Ngn),
    ) {
        let left = ((a + b).unwrap() + c).unwrap();
        let right = (a + (b + c).unwrap()).unwrap();
        prop_assert_eq!(left, right);
    }

    #[test]
    fn minor_units_round_trips(k in -1_000_000_000_000_i64..=1_000_000_000_000_i64) {
        prop_assert_eq!(Money::from_minor_units(k, Currency::Ngn).to_minor_units(), k);
    }

    #[test]
    fn splitting_conserves_the_total(
        total in arb_money(Currency::Ngn),
        n in 1_u32..=20,
    ) {
        let shares = split_evenly(total, NonZeroU32::new(n).unwrap());
        prop_assert_eq!(shares.len(), n as usize);
        prop_assert_eq!(sum(&shares), total);
        for share in &shares {
            prop_assert!(share.amount().scale() <= MAX_MONEY_SCALE);
        }
    }

    #[test]
    fn mixing_currencies_always_errors(
        a in arb_money(Currency::Ngn),
        b in arb_money(Currency::Usd),
    ) {
        prop_assert!((a + b).is_err());
        prop_assert!((a - b).is_err());
    }

    #[test]
    fn scale_bound_is_always_enforced(
        mantissa in any::<i64>(),
        scale in 0_u32..=8,
    ) {
        let result = Money::new(Decimal::new(mantissa, scale), Currency::Ngn);
        if scale <= MAX_MONEY_SCALE {
            prop_assert!(result.unwrap().amount().scale() <= MAX_MONEY_SCALE);
        } else {
            prop_assert!(result.is_err());
        }
    }
}

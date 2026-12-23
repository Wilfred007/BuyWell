//! Compute the platform's fee on a purchase.
//!
//! Lives in `app`, not `domain` — `domain` deliberately keeps `rust_decimal` a
//! dev-only dependency (every shipped `Money` arithmetic path there is
//! `Add`/`Sub`/`Money::multiply_by_quantity`), and a percentage rate is a raw
//! `Decimal` by nature. This mirrors `crates/app/src/wallet/pay_from_wallet.rs`'s
//! own precedent: "the fee is an amount, never a rate... the commerce phase
//! decides where that number comes from." `PlaceOrder` reads `rate` from
//! config and calls this once per store before building anything else.

use kudicall_common::{Money, RoundingPolicy, MAX_MONEY_SCALE};
use rust_decimal::Decimal;

use crate::error::UseCaseError;

/// Compute the platform's fee on `gross` at `rate` (a fraction — `0.05` means
/// 5%). Rounded half-up to `Money`'s maximum scale, so a rate that does not
/// divide evenly still yields a representable amount rather than erroring.
///
/// # Errors
/// A [`UseCaseError`] lifted from a domain/money failure if `gross`'s amount
/// and `rate` combine into something `Money` cannot represent — arithmetic
/// failures are never silently discarded.
pub fn compute_fee(gross: Money, rate: Decimal) -> Result<Money, UseCaseError> {
    let raw = gross.amount() * rate;
    let rounded = RoundingPolicy::HalfUp.round(raw, MAX_MONEY_SCALE);
    Ok(Money::new(rounded, gross.currency()).map_err(kudicall_domain::DomainError::from)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use kudicall_common::Currency;
    use rust_decimal::dec;

    #[test]
    fn computes_a_flat_percentage_fee() {
        let gross = Money::new(dec!(5000.00), Currency::Ngn).unwrap();
        let fee = compute_fee(gross, dec!(0.05)).unwrap();
        assert_eq!(fee, Money::new(dec!(250.0000), Currency::Ngn).unwrap());
    }

    #[test]
    fn rounds_half_up_to_the_maximum_scale() {
        // 33.33 * 0.025 = 0.83325 -> rounds to 0.8333 (half-up at 4dp).
        let gross = Money::new(dec!(33.33), Currency::Ngn).unwrap();
        let fee = compute_fee(gross, dec!(0.025)).unwrap();
        assert_eq!(fee, Money::new(dec!(0.8333), Currency::Ngn).unwrap());
    }

    #[test]
    fn a_zero_rate_yields_a_zero_fee() {
        let gross = Money::new(dec!(5000.00), Currency::Ngn).unwrap();
        let fee = compute_fee(gross, dec!(0.0)).unwrap();
        assert!(fee.is_zero());
    }
}

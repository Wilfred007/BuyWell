//! The commerce platform fee policy.
//!
//! Like `crate::wallet::withdrawal_fee::WithdrawalFee`, this decides *what to
//! do* with a configured value and never decides the value itself — the rate
//! comes from configuration with no default, so a deployment missing it fails
//! at boot rather than quietly charging (or waiving) a commission nobody set.
//! Unlike `WithdrawalFee`'s flat amount, this is a percentage — a flat rate,
//! not tiered; tiering is a real business decision this slice does not make.

use kudicall_common::Money;
use rust_decimal::Decimal;

use crate::commerce::pricing;
use crate::error::UseCaseError;
use kudicall_domain::error::DomainError;

/// What the platform charges on a purchase, as a fraction of the gross
/// amount (`0.05` = 5%).
#[derive(Debug, Clone, Copy)]
pub struct CommerceFeeRate {
    rate: Decimal,
}

impl CommerceFeeRate {
    /// Build the policy from the configured rate.
    ///
    /// # Errors
    /// [`DomainError::NonPositiveEntryAmount`] if `rate` is negative or
    /// greater than `1` (a fee larger than the purchase itself, or one that
    /// pays the buyer, is not a rate — it is a typo in configuration).
    pub fn new(rate: Decimal) -> Result<Self, DomainError> {
        if rate.is_sign_negative() || rate > Decimal::ONE {
            return Err(DomainError::NonPositiveEntryAmount);
        }
        Ok(Self { rate })
    }

    /// The fee for a purchase of `gross`.
    pub fn for_purchase(&self, gross: Money) -> Result<Money, UseCaseError> {
        pricing::compute_fee(gross, self.rate)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kudicall_common::Currency;
    use rust_decimal::dec;

    fn naira(amount: Decimal) -> Money {
        Money::new(amount, Currency::Ngn).expect("within the scale bound")
    }

    #[test]
    fn charges_the_configured_percentage() {
        let policy = CommerceFeeRate::new(dec!(0.05)).unwrap();
        assert_eq!(
            policy.for_purchase(naira(dec!(1000.00))).unwrap(),
            naira(dec!(50.0000))
        );
    }

    #[test]
    fn a_zero_rate_is_allowed() {
        let policy = CommerceFeeRate::new(dec!(0.0)).unwrap();
        assert!(policy.for_purchase(naira(dec!(1000.00))).unwrap().is_zero());
    }

    #[test]
    fn a_negative_rate_is_refused_at_construction() {
        assert!(matches!(
            CommerceFeeRate::new(dec!(-0.01)),
            Err(DomainError::NonPositiveEntryAmount)
        ));
    }

    #[test]
    fn a_rate_over_one_hundred_percent_is_refused_at_construction() {
        assert!(matches!(
            CommerceFeeRate::new(dec!(1.01)),
            Err(DomainError::NonPositiveEntryAmount)
        ));
    }

    #[test]
    fn exactly_one_hundred_percent_is_allowed() {
        let policy = CommerceFeeRate::new(dec!(1.0)).unwrap();
        assert_eq!(
            policy.for_purchase(naira(dec!(1000.00))).unwrap(),
            naira(dec!(1000.0000))
        );
    }
}

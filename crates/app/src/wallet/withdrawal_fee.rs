//! The withdrawal fee policy (ADR 0006).
//!
//! Like [`outbox_backoff`](crate::wallet::outbox_backoff), this module decides
//! *what to do* with a configured value and never decides the value itself. The
//! number comes from configuration that has no default, so a deployment missing
//! it fails at boot rather than quietly withdrawing for free.
//!
//! The fee is charged **on top** of the requested amount: a user asking for
//! ₦1,000 receives ₦1,000 and their wallet loses ₦1,010. That is the historical
//! behaviour and ADR 0006 keeps it deliberately, so the price does not move on
//! the same day the payout machinery is replaced.

use kudicall_common::Money;
use kudicall_domain::error::DomainError;

/// What the platform charges to send money to a bank account.
#[derive(Debug, Clone, Copy)]
pub struct WithdrawalFee {
    flat: Money,
}

impl WithdrawalFee {
    /// Build the policy from the configured flat amount.
    ///
    /// # Errors
    ///
    /// [`DomainError::NonPositiveEntryAmount`] if the configured fee is
    /// negative.
    pub fn flat(amount: Money) -> Result<Self, DomainError> {
        if amount.is_negative() {
            return Err(DomainError::NonPositiveEntryAmount);
        }
        Ok(Self { flat: amount })
    }

    /// The fee for a withdrawal of `amount`.
    ///
    /// # Errors
    ///
    /// [`DomainError::CurrencyMismatch`] if the withdrawal is in a currency the
    /// fee was not configured for.
    pub fn for_withdrawal(&self, amount: Money) -> Result<Money, DomainError> {
        if amount.currency() != self.flat.currency() {
            return Err(DomainError::CurrencyMismatch {
                left: amount.currency(),
                right: self.flat.currency(),
            });
        }
        Ok(self.flat)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kudicall_common::Currency;
    use rust_decimal::dec;

    fn naira(amount: rust_decimal::Decimal) -> Money {
        Money::new(amount, Currency::Ngn).expect("within the scale bound")
    }

    #[test]
    fn the_fee_is_the_configured_flat_amount_whatever_the_withdrawal() {
        let policy = WithdrawalFee::flat(naira(dec!(10))).expect("a valid fee");

        assert_eq!(
            policy.for_withdrawal(naira(dec!(1000))).expect("a fee"),
            naira(dec!(10))
        );
        assert_eq!(
            policy
                .for_withdrawal(naira(dec!(2_000_000)))
                .expect("a fee"),
            naira(dec!(10))
        );
    }

    #[test]
    fn a_configured_fee_of_zero_is_allowed() {
        // Not the same thing as an absent configuration: waiving the fee is a
        // decision someone can make, and it must be expressible without
        // reaching for a magic value.
        let policy = WithdrawalFee::flat(naira(dec!(0))).expect("zero is a price");

        assert_eq!(
            policy.for_withdrawal(naira(dec!(500))).expect("a fee"),
            naira(dec!(0))
        );
    }

    #[test]
    fn a_negative_fee_is_refused_at_construction() {
        // A negative fee credits the user on withdrawal. Refusing it here means
        // a typo in configuration fails the boot rather than paying people to
        // withdraw.
        let refused = WithdrawalFee::flat(naira(dec!(-1)));

        assert!(matches!(refused, Err(DomainError::NonPositiveEntryAmount)));
    }

    #[test]
    fn a_withdrawal_in_another_currency_is_refused_rather_than_charged_naira() {
        let policy = WithdrawalFee::flat(naira(dec!(10))).expect("a valid fee");

        let refused =
            policy.for_withdrawal(Money::new(dec!(100), Currency::Usd).expect("within scale"));

        assert!(matches!(refused, Err(DomainError::CurrencyMismatch { .. })));
    }
}

//! **Invariant: debits equal credits.** The rule that makes a ledger a ledger.
//!
//! What it protects: that money is never created or destroyed by a movement.
//! Every naira leaving one account arrives in another, so the system-wide sum of
//! (debits − credits) is zero at all times, and any discrepancy is provably a
//! defect rather than a matter of opinion.
//!
//! What breaks if it is violated: the ledger stops being reconcilable. A
//! one-sided entry means an account gained value with no counterparty, so
//! recomputing balances proves nothing and finance cannot tell a bug from a
//! fraud.
//!
//! # The two different sums
//!
//! This module sums **raw** debits and credits: direction only, orientation
//! ignored. That is the quantity conservation is stated over, and the one this
//! invariant checks.
//!
//! [`LedgerAccount::signed_effect`](crate::wallet::entity::LedgerAccount::signed_effect)
//! computes something different — the effect on a *balance*, which flips sign
//! according to the account's normal balance. Oriented balances do **not** sum
//! to zero across the system (liabilities are credit-normal, assets are
//! debit-normal), so a conservation property written over them would be false
//! for a perfectly correct ledger. The two must not be conflated.

use kudicall_common::Money;

use crate::error::DomainError;
use crate::wallet::entity::LedgerEntry;

/// The minimum number of legs in a transaction. Money always moves between at
/// least two accounts; a single-leg transaction cannot balance.
pub const MIN_ENTRIES: usize = 2;

/// Sum the debit legs and the credit legs separately.
///
/// # Errors
///
/// - [`DomainError::TooFewEntries`] if `entries` is empty.
/// - [`DomainError::CurrencyMismatch`] if the legs are not all in one currency
///   — surfaced by `Money` addition, which refuses to add across currencies.
pub fn totals(entries: &[LedgerEntry]) -> Result<(Money, Money), DomainError> {
    let first = entries.first().ok_or(DomainError::TooFewEntries)?;
    let mut debits = Money::zero(first.currency());
    let mut credits = Money::zero(first.currency());

    for entry in entries {
        if entry.is_debit() {
            debits = (debits + entry.amount())?;
        } else {
            credits = (credits + entry.amount())?;
        }
    }
    Ok((debits, credits))
}

/// Assert that `entries` form a balanced transaction.
///
/// # Errors
///
/// - [`DomainError::TooFewEntries`] if there are fewer than [`MIN_ENTRIES`].
/// - [`DomainError::UnbalancedTransaction`] if the sums differ. This is a defect
///   on our side, never a caller error, and maps to 500.
/// - [`DomainError::CurrencyMismatch`] if the legs mix currencies.
pub fn check(entries: &[LedgerEntry]) -> Result<(), DomainError> {
    if entries.len() < MIN_ENTRIES {
        return Err(DomainError::TooFewEntries);
    }
    let (debits, credits) = totals(entries)?;
    if debits != credits {
        return Err(DomainError::UnbalancedTransaction { debits, credits });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallet::entity::LedgerAccount;
    use kudicall_common::{Currency, LedgerAccountId, UserId};
    use rust_decimal::{dec, Decimal};

    fn ngn(v: Decimal) -> Money {
        Money::new(v, Currency::Ngn).expect("test fixture within scale")
    }

    fn account() -> LedgerAccount {
        LedgerAccount::user_wallet(
            LedgerAccountId::generate(),
            UserId::generate(),
            Currency::Ngn,
        )
    }

    #[test]
    fn a_two_leg_transfer_balances() {
        let (a, b) = (account(), account());
        let entries = vec![
            LedgerEntry::debit(&a, ngn(dec!(500.00))).unwrap(),
            LedgerEntry::credit(&b, ngn(dec!(500.00))).unwrap(),
        ];
        assert!(check(&entries).is_ok());
        let (debits, credits) = totals(&entries).unwrap();
        assert_eq!(debits, ngn(dec!(500.00)));
        assert_eq!(credits, ngn(dec!(500.00)));
    }

    #[test]
    fn a_three_leg_purchase_balances() {
        let (buyer, escrow, revenue) = (account(), account(), account());
        let entries = vec![
            LedgerEntry::debit(&buyer, ngn(dec!(5000.00))).unwrap(),
            LedgerEntry::credit(&escrow, ngn(dec!(4750.00))).unwrap(),
            LedgerEntry::credit(&revenue, ngn(dec!(250.00))).unwrap(),
        ];
        assert!(check(&entries).is_ok());
    }

    #[test]
    fn one_kobo_of_imbalance_is_rejected() {
        let (a, b) = (account(), account());
        let entries = vec![
            LedgerEntry::debit(&a, ngn(dec!(500.00))).unwrap(),
            LedgerEntry::credit(&b, ngn(dec!(499.99))).unwrap(),
        ];
        assert_eq!(
            check(&entries).unwrap_err(),
            DomainError::UnbalancedTransaction {
                debits: ngn(dec!(500.00)),
                credits: ngn(dec!(499.99)),
            }
        );
    }

    #[test]
    fn a_sub_kobo_imbalance_is_rejected_too() {
        // The historical truncating `(x * 100.0) as i64` lost about this much,
        // invisibly. Scale-4 amounts make the same loss a hard failure.
        let (a, b) = (account(), account());
        let entries = vec![
            LedgerEntry::debit(&a, ngn(dec!(500.0000))).unwrap(),
            LedgerEntry::credit(&b, ngn(dec!(499.9999))).unwrap(),
        ];
        assert!(matches!(
            check(&entries).unwrap_err(),
            DomainError::UnbalancedTransaction { .. }
        ));
    }

    #[test]
    fn a_single_leg_is_rejected_before_it_is_summed() {
        let a = account();
        let entries = vec![LedgerEntry::debit(&a, ngn(dec!(500.00))).unwrap()];
        assert_eq!(check(&entries).unwrap_err(), DomainError::TooFewEntries);
    }

    #[test]
    fn an_empty_entry_set_is_rejected() {
        assert_eq!(check(&[]).unwrap_err(), DomainError::TooFewEntries);
        assert_eq!(totals(&[]).unwrap_err(), DomainError::TooFewEntries);
    }

    #[test]
    fn two_legs_on_the_same_side_do_not_balance() {
        let (a, b) = (account(), account());
        let entries = vec![
            LedgerEntry::debit(&a, ngn(dec!(100.00))).unwrap(),
            LedgerEntry::debit(&b, ngn(dec!(100.00))).unwrap(),
        ];
        assert_eq!(
            check(&entries).unwrap_err(),
            DomainError::UnbalancedTransaction {
                debits: ngn(dec!(200.00)),
                credits: Money::zero(Currency::Ngn),
            }
        );
    }

    #[test]
    fn mixed_currencies_surface_as_a_currency_mismatch() {
        let ngn_account = account();
        let usd_account = LedgerAccount::user_wallet(
            LedgerAccountId::generate(),
            UserId::generate(),
            Currency::Usd,
        );
        let entries = vec![
            LedgerEntry::debit(&ngn_account, ngn(dec!(100.00))).unwrap(),
            LedgerEntry::credit(
                &usd_account,
                Money::new(dec!(100.00), Currency::Usd).unwrap(),
            )
            .unwrap(),
        ];
        assert_eq!(
            check(&entries).unwrap_err(),
            DomainError::CurrencyMismatch {
                left: Currency::Ngn,
                right: Currency::Usd,
            }
        );
    }
}

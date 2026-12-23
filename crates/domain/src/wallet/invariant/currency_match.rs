//! **Invariant: one currency per transaction.**
//!
//! What it protects: that the legs of a transaction are commensurable. Summing
//! ₦500 against $500 produces a number in no unit at all, and "it balanced" then
//! means nothing.
//!
//! What breaks if it is violated: a transaction that looks balanced while moving
//! wildly different values — exactly the failure `Money + Money` returning
//! `Result` exists to prevent. Cross-currency movement is a
//! *conversion*: two transactions at a documented rate, not one transaction with
//! two units inside it.

use kudicall_common::Currency;

use crate::error::DomainError;
use crate::wallet::entity::LedgerEntry;

/// The currency shared by every leg.
///
/// # Errors
///
/// - [`DomainError::TooFewEntries`] if `entries` is empty — there is no currency
///   to report.
/// - [`DomainError::CurrencyMismatch`] naming the first leg's currency and the
///   first leg that differs from it.
pub fn common_currency(entries: &[LedgerEntry]) -> Result<Currency, DomainError> {
    let first = entries.first().ok_or(DomainError::TooFewEntries)?;
    let currency = first.currency();

    for entry in &entries[1..] {
        if entry.currency() != currency {
            return Err(DomainError::CurrencyMismatch {
                left: currency,
                right: entry.currency(),
            });
        }
    }
    Ok(currency)
}

/// Assert every leg shares one currency.
///
/// # Errors
///
/// As [`common_currency`].
pub fn check(entries: &[LedgerEntry]) -> Result<(), DomainError> {
    common_currency(entries).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallet::entity::LedgerAccount;
    use kudicall_common::{LedgerAccountId, Money, UserId};

    fn account(currency: Currency) -> LedgerAccount {
        LedgerAccount::user_wallet(LedgerAccountId::generate(), UserId::generate(), currency)
    }

    fn money(major: &str, currency: Currency) -> Money {
        Money::new(major.parse().expect("test fixture parses"), currency)
            .expect("test fixture within scale")
    }

    #[test]
    fn a_single_currency_transaction_reports_that_currency() {
        let a = account(Currency::Ngn);
        let b = account(Currency::Ngn);
        let entries = vec![
            LedgerEntry::debit(&a, money("10.00", Currency::Ngn)).unwrap(),
            LedgerEntry::credit(&b, money("10.00", Currency::Ngn)).unwrap(),
        ];
        assert_eq!(common_currency(&entries).unwrap(), Currency::Ngn);
        assert!(check(&entries).is_ok());
    }

    #[test]
    fn a_mixed_currency_transaction_names_both_sides() {
        let ngn = account(Currency::Ngn);
        let usd = account(Currency::Usd);
        let entries = vec![
            LedgerEntry::debit(&ngn, money("10.00", Currency::Ngn)).unwrap(),
            LedgerEntry::credit(&usd, money("10.00", Currency::Usd)).unwrap(),
        ];
        assert_eq!(
            check(&entries).unwrap_err(),
            DomainError::CurrencyMismatch {
                left: Currency::Ngn,
                right: Currency::Usd,
            }
        );
    }

    #[test]
    fn the_mismatch_is_reported_against_the_first_leg() {
        // Three legs, NGN NGN USD: reported as NGN vs USD, so the message names
        // the transaction's currency first however deep the odd leg sits.
        let ngn = account(Currency::Ngn);
        let usd = account(Currency::Usd);
        let entries = vec![
            LedgerEntry::debit(&ngn, money("10.00", Currency::Ngn)).unwrap(),
            LedgerEntry::credit(&ngn, money("4.00", Currency::Ngn)).unwrap(),
            LedgerEntry::credit(&usd, money("6.00", Currency::Usd)).unwrap(),
        ];
        assert_eq!(
            check(&entries).unwrap_err(),
            DomainError::CurrencyMismatch {
                left: Currency::Ngn,
                right: Currency::Usd,
            }
        );
    }

    #[test]
    fn a_single_leg_still_has_a_common_currency() {
        // This invariant says nothing about leg count — that is double_entry's
        // job. Checking one rule at a time keeps the error precise.
        let a = account(Currency::Ngn);
        let entries = vec![LedgerEntry::debit(&a, money("10.00", Currency::Ngn)).unwrap()];
        assert_eq!(common_currency(&entries).unwrap(), Currency::Ngn);
    }

    #[test]
    fn an_empty_entry_set_has_no_currency_to_report() {
        assert_eq!(check(&[]).unwrap_err(), DomainError::TooFewEntries);
    }
}

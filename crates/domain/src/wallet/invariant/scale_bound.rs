//! **Invariant: every amount is strictly positive and fits four decimal
//! places.**
//!
//! What it protects: the agreement between the Rust model and the
//! `NUMERIC(20,4)` money columns. An amount with five decimal places has no
//! faithful representation in the database; storing it would round silently, and
//! the entry would then disagree with the transaction it belongs to.
//!
//! Scale 4 rather than 2 is deliberate: fee splits and percentage shares produce
//! sub-kobo intermediates, and rounding those at every step accumulates drift.
//! Money is rounded once, where it leaves the system.
//!
//! What breaks if it is violated: a transaction that balances in memory and not
//! in Postgres — the worst kind, because the imbalance appears at `COMMIT`, far
//! from the code that caused it.
//!
//! This is **defence in depth**. [`Money::new`](kudicall_common::Money::new)
//! already rejects an over-scaled amount, and
//! [`LedgerEntry::new`](crate::wallet::entity::LedgerEntry::new) already rejects
//! a non-positive one. This module re-checks at transaction assembly so a future
//! constructor that bypasses those cannot bypass this.

use kudicall_common::MAX_MONEY_SCALE;

use crate::error::DomainError;
use crate::wallet::entity::LedgerEntry;

/// Assert every leg's amount is strictly positive and within
/// [`MAX_MONEY_SCALE`] decimal places.
///
/// # Errors
///
/// - [`DomainError::NonPositiveEntryAmount`] for a zero or negative amount.
/// - [`DomainError::MoneyScaleExceeded`] for more than four decimal places.
pub fn check(entries: &[LedgerEntry]) -> Result<(), DomainError> {
    for entry in entries {
        let amount = entry.amount();
        if amount.is_zero() || amount.is_negative() {
            return Err(DomainError::NonPositiveEntryAmount);
        }
        if amount.amount().scale() > MAX_MONEY_SCALE {
            return Err(DomainError::MoneyScaleExceeded);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallet::entity::LedgerAccount;
    use crate::wallet::value_object::EntryDirection;
    use kudicall_common::{Currency, LedgerAccountId, Money, UserId};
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
    fn four_decimal_places_are_within_bounds() {
        let a = account();
        let entries = vec![
            LedgerEntry::debit(&a, ngn(dec!(0.0001))).unwrap(),
            LedgerEntry::credit(&a, ngn(dec!(1234.5678))).unwrap(),
        ];
        assert!(check(&entries).is_ok());
    }

    #[test]
    fn five_decimal_places_cannot_even_be_constructed() {
        // The first line of defence: Money refuses the amount outright, so no
        // entry carrying one exists for this invariant to catch.
        assert!(Money::new(dec!(1.00001), Currency::Ngn).is_err());
    }

    #[test]
    fn a_zero_amount_is_rejected() {
        // Also unreachable through LedgerEntry's own constructor — this is the
        // backstop for any future path that skips it.
        let entry = LedgerEntry::new(
            LedgerAccountId::generate(),
            EntryDirection::Debit,
            ngn(dec!(1.00)),
        )
        .unwrap();
        assert!(check(&[entry]).is_ok());
        assert_eq!(
            LedgerEntry::new(
                LedgerAccountId::generate(),
                EntryDirection::Debit,
                Money::zero(Currency::Ngn),
            )
            .unwrap_err(),
            DomainError::NonPositiveEntryAmount
        );
    }

    #[test]
    fn an_empty_entry_set_passes_vacuously() {
        // Leg count is double_entry's rule, not this one.
        assert!(check(&[]).is_ok());
    }
}

//! **Invariant: a user wallet or escrow account never holds a negative
//! balance.**
//!
//! What it protects: that a user cannot spend money they do not have, and that
//! we cannot release more escrow than a buyer ever deposited.
//!
//! What breaks if it is violated: real money leaves the building against a
//! balance that was never funded. This is the failure the whole subsystem exists
//! to prevent — the historical wallet path checked a balance it had already
//! read, without a lock, and let concurrent withdrawals both pass.
//!
//! # Why this is not checked inside `LedgerTransaction`
//!
//! A transaction in isolation cannot know an account's balance; it only knows
//! its own legs. So unlike the other three invariants, this one is **not** run
//! by the transaction constructor. It is applied *after projection*, by whoever
//! holds the balances:
//!
//! - [`InMemoryLedger`](crate::wallet::test_support::InMemoryLedger) in tests,
//!   which applies it per affected account and rejects the whole transaction if
//!   any account would go negative;
//! - the O3 use cases in production, **under a row lock** on the balance
//!   snapshot taken before the check and held to `COMMIT`. Without the lock this
//!   check is advisory: two concurrent debits each read a sufficient balance and
//!   both pass.
//!
//! Gateway, settlement, and revenue accounts are exempt — they go negative
//! legitimately while funds are in transit, and constraining them would reject
//! correct transactions.

use kudicall_common::Money;

use crate::error::DomainError;
use crate::wallet::entity::LedgerAccount;

/// Assert that `balance` is legal for `account`.
///
/// # Errors
///
/// [`DomainError::InsufficientFunds`] if the account may not go negative and
/// `balance` is below zero. `required` reports the shortfall — how much the
/// account is short by, not the whole attempted amount.
pub fn check_balance(account: &LedgerAccount, balance: Money) -> Result<(), DomainError> {
    if account.may_go_negative() || !balance.is_negative() {
        return Ok(());
    }
    let shortfall = (Money::zero(balance.currency()) - balance)?;
    Err(DomainError::InsufficientFunds {
        balance: Money::zero(balance.currency()),
        required: shortfall,
    })
}

/// Assert that applying `effect` to `balance_before` leaves `account` legal.
///
/// `effect` is a *signed* balance effect, as produced by
/// [`LedgerAccount::signed_effect`] — negative for a movement that reduces this
/// account.
///
/// # Errors
///
/// [`DomainError::InsufficientFunds`] carrying the balance the account actually
/// held and the amount the movement needed, so the caller can report both
/// without recomputing either.
pub fn check(
    account: &LedgerAccount,
    balance_before: Money,
    effect: Money,
) -> Result<(), DomainError> {
    if account.may_go_negative() {
        return Ok(());
    }
    let after = (balance_before + effect)?;
    if !after.is_negative() {
        return Ok(());
    }
    // `effect` is negative here (a positive effect cannot push a non-negative
    // balance below zero), so negating it gives the amount that was needed.
    let required = (Money::zero(effect.currency()) - effect)?;
    Err(DomainError::InsufficientFunds {
        balance: balance_before,
        required,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallet::value_object::{EntryDirection, LedgerAccountKind};
    use kudicall_common::{Currency, LedgerAccountId, UserId};
    use rust_decimal::{dec, Decimal};

    fn ngn(v: Decimal) -> Money {
        Money::new(v, Currency::Ngn).expect("test fixture within scale")
    }

    fn wallet() -> LedgerAccount {
        LedgerAccount::user_wallet(
            LedgerAccountId::generate(),
            UserId::generate(),
            Currency::Ngn,
        )
    }

    fn platform(kind: LedgerAccountKind) -> LedgerAccount {
        LedgerAccount::platform(LedgerAccountId::generate(), kind, Currency::Ngn).unwrap()
    }

    #[test]
    fn a_wallet_may_spend_exactly_its_balance() {
        let account = wallet();
        let effect = account
            .signed_effect(EntryDirection::Debit, ngn(dec!(500.00)))
            .unwrap();
        assert!(check(&account, ngn(dec!(500.00)), effect).is_ok());
    }

    #[test]
    fn a_wallet_may_not_spend_one_kobo_more_than_it_holds() {
        let account = wallet();
        let effect = account
            .signed_effect(EntryDirection::Debit, ngn(dec!(500.01)))
            .unwrap();
        assert_eq!(
            check(&account, ngn(dec!(500.00)), effect).unwrap_err(),
            DomainError::InsufficientFunds {
                balance: ngn(dec!(500.00)),
                required: ngn(dec!(500.01)),
            }
        );
    }

    #[test]
    fn the_shortfall_is_detected_at_sub_kobo_scale() {
        let account = wallet();
        let effect = account
            .signed_effect(EntryDirection::Debit, ngn(dec!(500.0001)))
            .unwrap();
        assert!(matches!(
            check(&account, ngn(dec!(500.0000)), effect).unwrap_err(),
            DomainError::InsufficientFunds { .. }
        ));
    }

    #[test]
    fn escrow_may_not_release_more_than_it_holds() {
        let escrow = platform(LedgerAccountKind::Escrow);
        let effect = escrow
            .signed_effect(EntryDirection::Debit, ngn(dec!(4750.01)))
            .unwrap();
        assert!(matches!(
            check(&escrow, ngn(dec!(4750.00)), effect).unwrap_err(),
            DomainError::InsufficientFunds { .. }
        ));
    }

    #[test]
    fn gateway_settlement_and_revenue_may_go_negative() {
        for kind in [
            LedgerAccountKind::PaymentGateway,
            LedgerAccountKind::SettlementBank,
            LedgerAccountKind::PlatformRevenue,
        ] {
            let account = platform(kind);
            let effect = account
                .signed_effect(EntryDirection::Credit, ngn(dec!(1_000_000.00)))
                .unwrap();
            assert!(
                check(&account, Money::zero(Currency::Ngn), effect).is_ok(),
                "{kind} must be allowed to go negative"
            );
        }
    }

    #[test]
    fn crediting_a_wallet_is_always_allowed() {
        let account = wallet();
        let effect = account
            .signed_effect(EntryDirection::Credit, ngn(dec!(1.00)))
            .unwrap();
        assert!(check(&account, Money::zero(Currency::Ngn), effect).is_ok());
    }

    #[test]
    fn check_balance_reports_the_shortfall_of_an_already_negative_balance() {
        let account = wallet();
        assert!(check_balance(&account, Money::zero(Currency::Ngn)).is_ok());
        assert!(check_balance(&account, ngn(dec!(0.0001))).is_ok());
        assert_eq!(
            check_balance(&account, ngn(dec!(-25.00))).unwrap_err(),
            DomainError::InsufficientFunds {
                balance: Money::zero(Currency::Ngn),
                required: ngn(dec!(25.00)),
            }
        );
    }

    #[test]
    fn check_balance_permits_a_negative_gateway_balance() {
        let gateway = platform(LedgerAccountKind::PaymentGateway);
        assert!(check_balance(&gateway, ngn(dec!(-999.99))).is_ok());
    }
}

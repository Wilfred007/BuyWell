//! Domain service: build a balanced two-leg transfer between accounts.

use kudicall_common::Money;

use crate::error::DomainError;
use crate::wallet::entity::{LedgerAccount, LedgerEntry, LedgerTransactionDraft};
use crate::wallet::value_object::{InitiatedVia, LedgerTransactionKind};

/// Build a transfer of `amount` from one account to another.
///
/// Returns a **draft**, not a finished transaction: the caller supplies the
/// transaction id, the idempotency key, the acting user, and decides whether it
/// posts immediately or stays pending. The service's job is the legs, and only
/// the legs — everything about *who asked* and *when* belongs to the use case.
///
/// Two legs, by construction: debit the source, credit the destination. There is
/// no fee here. A transfer with a fee is a three-leg movement whose fee amount
/// is a business rule, so it lives in the use case that knows the rule, not in a
/// service that would have to invent one (see
/// [`escrow::build_purchase`](crate::wallet::service::escrow::build_purchase)
/// for the shape).
///
/// This does **not** check that `from` holds enough. Sufficiency depends on a
/// balance, which a service with no I/O cannot see; it is
/// [`non_negative`](crate::wallet::invariant::non_negative), applied after
/// projection and under a row lock.
///
/// # Errors
///
/// - [`DomainError::SelfTransfer`] if both sides are the same account. It would
///   balance while moving nothing, and would sit in the journal looking like a
///   real movement.
/// - [`DomainError::NonPositiveEntryAmount`] if `amount` is zero or negative.
/// - [`DomainError::InactiveAccount`] if either account is closed.
/// - [`DomainError::AccountCurrencyMismatch`] if `amount` is not in both
///   accounts' currency.
pub fn build(
    from: &LedgerAccount,
    to: &LedgerAccount,
    amount: Money,
    initiated_via: InitiatedVia,
) -> Result<LedgerTransactionDraft, DomainError> {
    if from.id() == to.id() {
        return Err(DomainError::SelfTransfer);
    }
    Ok(
        LedgerTransactionDraft::new(LedgerTransactionKind::Transfer, initiated_via)
            .entry(LedgerEntry::debit(from, amount)?)
            .entry(LedgerEntry::credit(to, amount)?)
            .description("wallet transfer"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallet::value_object::{EntryDirection, LedgerAccountKind, TransactionStatus};
    use chrono::{DateTime, Utc};
    use kudicall_common::{Currency, LedgerAccountId, LedgerTransactionId, UserId};
    use rust_decimal::{dec, Decimal};

    fn ngn(v: Decimal) -> Money {
        Money::new(v, Currency::Ngn).expect("test fixture within scale")
    }

    fn now() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-08-05T09:00:00Z")
            .expect("fixed test instant parses")
            .with_timezone(&Utc)
    }

    fn wallet() -> LedgerAccount {
        LedgerAccount::user_wallet(
            LedgerAccountId::generate(),
            UserId::generate(),
            Currency::Ngn,
        )
    }

    #[test]
    fn a_transfer_debits_the_source_and_credits_the_destination() {
        let (from, to) = (wallet(), wallet());
        let tx = build(&from, &to, ngn(dec!(2500.00)), InitiatedVia::Api)
            .unwrap()
            .post(LedgerTransactionId::generate(), now())
            .unwrap();

        assert_eq!(tx.kind(), LedgerTransactionKind::Transfer);
        assert_eq!(tx.status(), TransactionStatus::Posted);
        assert_eq!(tx.entries().len(), 2);

        let debit = &tx.entries()[0];
        assert_eq!(debit.account_id(), from.id());
        assert_eq!(debit.direction(), EntryDirection::Debit);
        assert_eq!(debit.amount(), ngn(dec!(2500.00)));

        let credit = &tx.entries()[1];
        assert_eq!(credit.account_id(), to.id());
        assert_eq!(credit.direction(), EntryDirection::Credit);
        assert_eq!(credit.amount(), ngn(dec!(2500.00)));
    }

    #[test]
    fn a_transfer_balances() {
        let (from, to) = (wallet(), wallet());
        let tx = build(&from, &to, ngn(dec!(0.0001)), InitiatedVia::Api)
            .unwrap()
            .post(LedgerTransactionId::generate(), now())
            .unwrap();
        assert_eq!(tx.total_debits().unwrap(), tx.total_credits().unwrap());
    }

    #[test]
    fn a_transfer_to_the_same_account_is_refused() {
        let account = wallet();
        assert_eq!(
            build(&account, &account, ngn(dec!(100.00)), InitiatedVia::Api).unwrap_err(),
            DomainError::SelfTransfer
        );
    }

    #[test]
    fn a_zero_transfer_is_refused() {
        let (from, to) = (wallet(), wallet());
        assert_eq!(
            build(&from, &to, Money::zero(Currency::Ngn), InitiatedVia::Api).unwrap_err(),
            DomainError::NonPositiveEntryAmount
        );
    }

    #[test]
    fn a_negative_transfer_is_refused() {
        // Otherwise "transfer minus ₦100 to Bob" would be "take ₦100 from Bob".
        let (from, to) = (wallet(), wallet());
        assert_eq!(
            build(&from, &to, ngn(dec!(-100.00)), InitiatedVia::Api).unwrap_err(),
            DomainError::NonPositiveEntryAmount
        );
    }

    #[test]
    fn a_transfer_out_of_a_closed_account_is_refused() {
        let (mut from, to) = (wallet(), wallet());
        from.deactivate();
        assert_eq!(
            build(&from, &to, ngn(dec!(100.00)), InitiatedVia::Api).unwrap_err(),
            DomainError::InactiveAccount
        );
    }

    #[test]
    fn a_transfer_into_a_closed_account_is_refused() {
        let (from, mut to) = (wallet(), wallet());
        to.deactivate();
        assert_eq!(
            build(&from, &to, ngn(dec!(100.00)), InitiatedVia::Api).unwrap_err(),
            DomainError::InactiveAccount
        );
    }

    #[test]
    fn a_cross_currency_transfer_is_refused() {
        let from = wallet();
        let to = LedgerAccount::user_wallet(
            LedgerAccountId::generate(),
            UserId::generate(),
            Currency::Usd,
        );
        assert_eq!(
            build(&from, &to, ngn(dec!(100.00)), InitiatedVia::Api).unwrap_err(),
            DomainError::AccountCurrencyMismatch
        );
    }

    #[test]
    fn a_transfer_may_involve_a_platform_account() {
        // Funding a wallet from the gateway float is the same two legs.
        let gateway = LedgerAccount::platform(
            LedgerAccountId::generate(),
            LedgerAccountKind::PaymentGateway,
            Currency::Ngn,
        )
        .unwrap();
        let to = wallet();
        assert!(build(&gateway, &to, ngn(dec!(5000.00)), InitiatedVia::Webhook).is_ok());
    }

    #[test]
    fn the_caller_owns_the_audit_fields() {
        let (from, to) = (wallet(), wallet());
        let actor = UserId::generate();
        let key = kudicall_common::IdempotencyKey::generate();
        let tx = build(&from, &to, ngn(dec!(10.00)), InitiatedVia::Api)
            .unwrap()
            .initiated_by(actor)
            .idempotency_key(key)
            .post(LedgerTransactionId::generate(), now())
            .unwrap();
        assert_eq!(tx.initiated_by(), Some(actor));
        assert_eq!(tx.idempotency_key(), Some(key));
    }
}

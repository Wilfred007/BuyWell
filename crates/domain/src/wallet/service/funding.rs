//! Domain service: build the two legs of a settled inbound payment.

use kudicall_common::Money;

use crate::error::DomainError;
use crate::wallet::entity::{LedgerAccount, LedgerEntry, LedgerTransactionDraft};
use crate::wallet::value_object::{InitiatedVia, LedgerAccountKind, LedgerTransactionKind};

/// Build the movement that credits a user's wallet from a payment the provider
/// has confirmed.
///
/// Two legs: **debit** the payment gateway, **credit** the wallet. The gateway
/// account is debit-normal — an asset — so debiting it is what records that the
/// platform is now owed this money by the processor. It stops being owed when a
/// later settlement movement takes it from the gateway to the bank; that is a
/// separate transaction, and reconciliation's business.
///
/// This service does **not** decide that a payment happened. It is called with a
/// confirmation already in hand, from a webhook the caller has verified. Calling
/// it on an unverified event would credit a wallet on a stranger's say-so.
///
/// # Errors
///
/// - [`DomainError::UnexpectedAccountKind`] unless `gateway` is a
///   [`PaymentGateway`](LedgerAccountKind::PaymentGateway) account and `wallet`
///   is a [`UserWallet`](LedgerAccountKind::UserWallet) one.
/// - [`DomainError::NonPositiveEntryAmount`] if `amount` is zero or negative. A
///   funding of nothing is not a funding.
/// - [`DomainError::InactiveAccount`] if either account is closed.
/// - [`DomainError::AccountCurrencyMismatch`] if `amount` is not in both
///   accounts' currency.
pub fn build(
    gateway: &LedgerAccount,
    wallet: &LedgerAccount,
    amount: Money,
    initiated_via: InitiatedVia,
) -> Result<LedgerTransactionDraft, DomainError> {
    if gateway.kind() != LedgerAccountKind::PaymentGateway
        || wallet.kind() != LedgerAccountKind::UserWallet
    {
        return Err(DomainError::UnexpectedAccountKind);
    }

    Ok(
        LedgerTransactionDraft::new(LedgerTransactionKind::Funding, initiated_via)
            .entry(LedgerEntry::debit(gateway, amount)?)
            .entry(LedgerEntry::credit(wallet, amount)?)
            .description("wallet funding"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallet::value_object::{EntryDirection, TransactionStatus};
    use chrono::{DateTime, Utc};
    use kudicall_common::{Currency, LedgerAccountId, LedgerTransactionId, UserId};
    use rust_decimal::dec;

    fn now() -> DateTime<Utc> {
        DateTime::from_timestamp(1_786_000_000, 0).expect("a valid instant")
    }

    fn naira(amount: rust_decimal::Decimal) -> Money {
        Money::new(amount, Currency::Ngn).expect("within the scale bound")
    }

    fn gateway() -> LedgerAccount {
        LedgerAccount::platform(
            LedgerAccountId::generate(),
            LedgerAccountKind::PaymentGateway,
            Currency::Ngn,
        )
        .expect("a platform account")
    }

    fn wallet() -> LedgerAccount {
        LedgerAccount::user_wallet(
            LedgerAccountId::generate(),
            UserId::generate(),
            Currency::Ngn,
        )
    }

    #[test]
    fn funding_debits_the_gateway_and_credits_the_wallet() {
        let gateway = gateway();
        let wallet = wallet();
        let transaction = build(&gateway, &wallet, naira(dec!(5000)), InitiatedVia::Webhook)
            .expect("a well-formed funding")
            .post(LedgerTransactionId::generate(), now())
            .expect("the legs balance");

        assert_eq!(transaction.kind(), LedgerTransactionKind::Funding);
        assert_eq!(transaction.status(), TransactionStatus::Posted);
        assert_eq!(transaction.entries().len(), 2);
        assert_eq!(transaction.entries()[0].account_id(), gateway.id());
        assert_eq!(transaction.entries()[0].direction(), EntryDirection::Debit);
        assert_eq!(transaction.entries()[1].account_id(), wallet.id());
        assert_eq!(transaction.entries()[1].direction(), EntryDirection::Credit);
    }

    #[test]
    fn the_accounts_must_be_the_right_kinds() {
        // Funding "from" a settlement account, or "into" the platform's own
        // revenue, would balance perfectly and mean something entirely different.
        let settlement = LedgerAccount::platform(
            LedgerAccountId::generate(),
            LedgerAccountKind::SettlementBank,
            Currency::Ngn,
        )
        .expect("a platform account");

        assert!(matches!(
            build(
                &settlement,
                &wallet(),
                naira(dec!(10)),
                InitiatedVia::Webhook
            ),
            Err(DomainError::UnexpectedAccountKind)
        ));
        assert!(matches!(
            build(
                &gateway(),
                &settlement,
                naira(dec!(10)),
                InitiatedVia::Webhook
            ),
            Err(DomainError::UnexpectedAccountKind)
        ));
    }

    #[test]
    fn a_zero_funding_is_refused() {
        assert!(matches!(
            build(
                &gateway(),
                &wallet(),
                Money::zero(Currency::Ngn),
                InitiatedVia::Webhook
            ),
            Err(DomainError::NonPositiveEntryAmount)
        ));
    }
}

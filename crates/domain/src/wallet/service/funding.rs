//! Domain service: build the two legs of a settled inbound payment.

use kudicall_common::Money;

use crate::error::DomainError;
use crate::wallet::entity::{LedgerAccount, LedgerEntry, LedgerTransactionDraft};
use crate::wallet::value_object::{InitiatedVia, LedgerAccountKind, LedgerTransactionKind};

/// The journal description every funding carries, before a provider is named.
const FUNDING_DESCRIPTION: &str = "wallet funding";

/// What follows the base description when a rail other than the original names
/// itself: `"wallet funding via stellar"`.
const VIA: &str = " via ";

/// The journal description for a funding through `provider`.
///
/// # Why a description carries the provider
///
/// A ledger transaction does not record which provider it came from — its
/// idempotency key is a hash, and every rail's funding is the same
/// [`Funding`](crate::wallet::value_object::LedgerTransactionKind::Funding)
/// kind. A reconciliation job diffing "every funding in the window" against *its
/// own* provider's list would therefore report every other rail's credits as
/// critical "missing from provider" mismatches. The description is the one place
/// a funding can say where it came from without a schema change.
///
/// Paystack, the original rail, keeps the bare `"wallet funding"`, so every
/// existing row and test is unchanged and an **unmarked** funding is read as
/// Paystack's. Only a later rail adds `" via <provider>"`.
pub fn description_for(provider: &str) -> String {
    if provider == "paystack" {
        FUNDING_DESCRIPTION.to_string()
    } else {
        format!("{FUNDING_DESCRIPTION}{VIA}{provider}")
    }
}

/// The rail a funding description names, if it names one other than the
/// original. `None` means unmarked — Paystack, or a description this module did
/// not write.
pub fn marked_provider(description: &str) -> Option<&str> {
    description
        .strip_prefix(FUNDING_DESCRIPTION)
        .and_then(|rest| rest.strip_prefix(VIA))
        .filter(|provider| !provider.is_empty())
}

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

    #[test]
    fn paystack_keeps_the_original_description_and_other_rails_name_themselves() {
        assert_eq!(description_for("paystack"), "wallet funding");
        assert_eq!(description_for("stellar"), "wallet funding via stellar");
    }

    #[test]
    fn a_description_names_its_rail_only_when_it_was_marked() {
        assert_eq!(
            marked_provider("wallet funding via stellar"),
            Some("stellar")
        );
        assert_eq!(
            marked_provider("wallet funding"),
            None,
            "unmarked is Paystack's"
        );
        assert_eq!(
            marked_provider(""),
            None,
            "a test fixture with no description"
        );
        assert_eq!(marked_provider("wallet funding via "), None);
        assert_eq!(marked_provider("something else via stellar"), None);
    }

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

//! The [`ReconciliationIssue`] entity: one detected disagreement between a
//! payment provider's record of a transaction and our own ledger's record of
//! it (P9-04).

use chrono::{DateTime, Utc};
use kudicall_common::{LedgerTransactionId, ReconciliationIssueId};

use crate::wallet::port::PaymentProvider;
use crate::wallet::service::reconciliation::Mismatch;

/// A reconciliation mismatch, captured for a human to act on.
///
/// Write-only from `domain`'s point of view for now: nothing here resolves
/// an issue, because nothing calls that yet (no admin workflow reads this
/// table today). The `resolved`/`resolved_at` columns in the migration exist
/// for that later workflow — "don't build for hypothetical
/// future requirements" is why the entity doesn't carry fields nothing sets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReconciliationIssue {
    id: ReconciliationIssueId,
    provider: PaymentProvider,
    /// The provider's reference for this transaction, if the caller has one
    /// to give. For Paystack collections this is absent exactly when the
    /// provider never mentioned the transaction at all
    /// ([`Mismatch::MissingFromProvider`], [`Mismatch::StuckPending`]). For
    /// Monnify disbursements it is present even then, since the reference is
    /// the ledger's own idempotency key rather than something learned from
    /// the provider.
    provider_reference: Option<String>,
    /// The ledger transaction this mismatch concerns, if we have one —
    /// absent only for [`Mismatch::MissingFromLedger`], where the ledger
    /// has never heard of it.
    ledger_transaction_id: Option<LedgerTransactionId>,
    mismatch: Mismatch,
    detected_at: DateTime<Utc>,
}

impl ReconciliationIssue {
    /// Record a mismatch a reconciliation pass just found.
    pub fn detected(
        id: ReconciliationIssueId,
        provider: PaymentProvider,
        provider_reference: Option<String>,
        ledger_transaction_id: Option<LedgerTransactionId>,
        mismatch: Mismatch,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            provider,
            provider_reference,
            ledger_transaction_id,
            mismatch,
            detected_at: now,
        }
    }

    /// The issue's identifier.
    pub fn id(&self) -> ReconciliationIssueId {
        self.id
    }

    /// Which provider this mismatch concerns.
    pub fn provider(&self) -> PaymentProvider {
        self.provider
    }

    /// The provider's reference, if the mismatch carries one.
    pub fn provider_reference(&self) -> Option<&str> {
        self.provider_reference.as_deref()
    }

    /// The ledger transaction, if the mismatch carries one.
    pub fn ledger_transaction_id(&self) -> Option<LedgerTransactionId> {
        self.ledger_transaction_id
    }

    /// The mismatch itself — its class carries its own [`Severity`](crate::wallet::service::reconciliation::Severity)
    /// via [`Mismatch::severity`].
    pub fn mismatch(&self) -> Mismatch {
        self.mismatch
    }

    /// When this pass found it.
    pub fn detected_at(&self) -> DateTime<Utc> {
        self.detected_at
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kudicall_common::Currency;
    use rust_decimal::dec;

    fn now() -> DateTime<Utc> {
        DateTime::from_timestamp(1_786_000_000, 0).expect("a valid instant")
    }

    #[test]
    fn a_detected_issue_carries_everything_it_was_given() {
        let ledger_id = LedgerTransactionId::generate();
        let issue = ReconciliationIssue::detected(
            ReconciliationIssueId::generate(),
            PaymentProvider::Paystack,
            Some("T123456789".to_string()),
            Some(ledger_id),
            Mismatch::AmountMismatch {
                ledger: kudicall_common::Money::new(dec!(1000), Currency::Ngn).unwrap(),
                provider: kudicall_common::Money::new(dec!(999), Currency::Ngn).unwrap(),
            },
            now(),
        );

        assert_eq!(issue.provider(), PaymentProvider::Paystack);
        assert_eq!(issue.provider_reference(), Some("T123456789"));
        assert_eq!(issue.ledger_transaction_id(), Some(ledger_id));
        assert_eq!(issue.detected_at(), now());
        assert!(matches!(issue.mismatch(), Mismatch::AmountMismatch { .. }));
    }
}

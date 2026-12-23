//! `ReconcilePaystackTransactions` (P9-01/03/04/05): diff Paystack's own
//! record of collection transactions against the ledger and record what
//! disagrees.

use std::collections::HashSet;
use std::sync::Arc;

use chrono::Duration;
use kudicall_common::{Clock, IdempotencyKey, ReconciliationIssueId};
use kudicall_domain::wallet::entity::ReconciliationIssue;
use kudicall_domain::wallet::port::{
    LedgerRepository, PaymentProvider, PaystackTransactionFetcher, ReconciliationIssueRepository,
};
use kudicall_domain::wallet::service::funding;
use kudicall_domain::wallet::service::reconciliation::{classify, LedgerRecord, ProviderRecord};
use kudicall_domain::wallet::value_object::LedgerTransactionKind;

use crate::error::UseCaseError;
use crate::wallet::reconciliation_outcome::ReconciliationOutcome;

/// Reconcile Paystack collections against the ledger for a trailing window.
pub struct ReconcilePaystackTransactions {
    fetcher: Arc<dyn PaystackTransactionFetcher>,
    ledger: Arc<dyn LedgerRepository>,
    issues: Arc<dyn ReconciliationIssueRepository>,
    clock: Arc<dyn Clock>,
}

impl ReconcilePaystackTransactions {
    /// Build the use case.
    pub fn new(
        fetcher: Arc<dyn PaystackTransactionFetcher>,
        ledger: Arc<dyn LedgerRepository>,
        issues: Arc<dyn ReconciliationIssueRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            fetcher,
            ledger,
            issues,
            clock,
        }
    }

    /// Run one reconciliation pass over the trailing `window`.
    ///
    /// # Two directions, one pass
    ///
    /// Paystack's own fetch drives the "in provider, not (or wrongly) in
    /// ledger" classes (`MissingFromLedger`, `AmountMismatch`,
    /// `StatusMismatch`): each fetched transaction's reference re-derives the
    /// same [`IdempotencyKey`] [`FundWallet`](crate::wallet::fund_wallet::FundWallet)
    /// used to write it, so the matching ledger transaction (if any) is a
    /// direct lookup, never a fuzzy join.
    ///
    /// The reverse direction — a `funding`-kind ledger transaction the fetch
    /// never mentioned at all (`MissingFromProvider`, `StuckPending`) — needs
    /// the ledger's own view of the window, via
    /// [`LedgerRepository::find_since`], diffed against every key the fetch
    /// *did* see.
    ///
    /// # Errors
    ///
    /// The fetch failing, or a storage error from either repository —
    /// propagated rather than caught, on the same reasoning as
    /// [`PaystackTransactionFetcher::list_since`]'s own docs: a partial
    /// reconciliation pass must not report itself as a healthy one.
    pub async fn execute(&self, window: Duration) -> Result<ReconciliationOutcome, UseCaseError> {
        let now = self.clock.now();
        let since = now - window;
        let mut outcome = ReconciliationOutcome::default();
        let mut seen_keys: HashSet<IdempotencyKey> = HashSet::new();

        for fetched in self.fetcher.list_since(since).await? {
            let key = IdempotencyKey::derive("paystack", &fetched.reference);
            seen_keys.insert(key);

            let ledger_tx = self.ledger.find_by_idempotency_key(key).await?;
            let ledger_record = match &ledger_tx {
                Some(tx) => Some(LedgerRecord {
                    transaction_id: tx.id(),
                    status: tx.status(),
                    amount: tx.total_credits()?,
                    created_at: tx.created_at(),
                }),
                None => None,
            };
            let provider_record = ProviderRecord {
                status: fetched.status,
                amount: fetched.amount,
            };

            if let Some(mismatch) = classify(ledger_record.as_ref(), Some(&provider_record), now) {
                let issue = ReconciliationIssue::detected(
                    ReconciliationIssueId::generate(),
                    PaymentProvider::Paystack,
                    Some(fetched.reference.clone()),
                    ledger_record.as_ref().map(|l| l.transaction_id),
                    mismatch,
                    now,
                );
                self.issues.record(&issue).await?;
                outcome.record(mismatch.severity());
            }
        }

        for tx in self
            .ledger
            .find_since(LedgerTransactionKind::Funding, since)
            .await?
        {
            let already_matched = tx
                .idempotency_key()
                .is_some_and(|key| seen_keys.contains(&key));
            if already_matched {
                continue;
            }

            // Another rail's credit is that rail's to reconcile. Without this,
            // every Stellar deposit in the window would be reported here as a
            // critical "recorded, never moved" mismatch. Unmarked fundings —
            // every one written before a second rail existed — are Paystack's.
            if funding::marked_provider(tx.description()).is_some() {
                continue;
            }

            let ledger_record = LedgerRecord {
                transaction_id: tx.id(),
                status: tx.status(),
                amount: tx.total_credits()?,
                created_at: tx.created_at(),
            };

            if let Some(mismatch) = classify(Some(&ledger_record), None, now) {
                let issue = ReconciliationIssue::detected(
                    ReconciliationIssueId::generate(),
                    PaymentProvider::Paystack,
                    None,
                    Some(tx.id()),
                    mismatch,
                    now,
                );
                self.issues.record(&issue).await?;
                outcome.record(mismatch.severity());
            }
        }

        Ok(outcome)
    }
}

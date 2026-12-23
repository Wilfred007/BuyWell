//! `ReconcileMonnifyDisbursements` (P9-02/03/04/05): diff Monnify's own
//! record of each disbursement we dispatched against the ledger and record
//! what disagrees.
//!
//! # One direction only, and why that is sound
//!
//! [`ReconcilePaystackTransactions`](crate::wallet::reconcile_paystack_transactions::ReconcilePaystackTransactions)
//! runs in both directions because a card payer can complete a Paystack
//! checkout the ledger never hears about (a missed webhook, or worse). A
//! disbursement cannot happen that way: Monnify never originates a transfer
//! we did not ask for, and every transfer we ask for carries a reference we
//! minted ourselves — the withdrawal's own idempotency key, per
//! [`MonnifyPayoutProvider`](kudicall_infra::monnify::MonnifyPayoutProvider)'s
//! docs. So the ledger's own view of what it dispatched is already the
//! complete set of references worth asking Monnify about; there is no
//! `MissingFromLedger` class to find by listing Monnify's side first, and
//! Monnify's list endpoint has no verifiable response schema to drive that
//! direction with anyway (see the architecture reference's P9-02 note).

use std::sync::Arc;

use chrono::Duration;
use kudicall_common::{Clock, Currency, ReconciliationIssueId};
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::entity::ReconciliationIssue;
use kudicall_domain::wallet::port::{
    LedgerRepository, MonnifyDisbursementFetcher, PaymentProvider, ReconciliationIssueRepository,
};
use kudicall_domain::wallet::service::reconciliation::{classify, LedgerRecord, ProviderRecord};
use kudicall_domain::wallet::value_object::{LedgerAccountKind, LedgerTransactionKind};

use crate::error::UseCaseError;
use crate::wallet::reconciliation_outcome::ReconciliationOutcome;

/// Reconcile Monnify disbursements against the ledger for a trailing window.
pub struct ReconcileMonnifyDisbursements {
    fetcher: Arc<dyn MonnifyDisbursementFetcher>,
    ledger: Arc<dyn LedgerRepository>,
    issues: Arc<dyn ReconciliationIssueRepository>,
    clock: Arc<dyn Clock>,
}

impl ReconcileMonnifyDisbursements {
    /// Build the use case.
    pub fn new(
        fetcher: Arc<dyn MonnifyDisbursementFetcher>,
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
    /// # What "the ledger's amount" means here
    ///
    /// A withdrawal debits the user's wallet `amount + fee` but only
    /// disburses `amount` — the fee is platform revenue, never sent to
    /// Monnify. Comparing against
    /// [`LedgerTransaction::total_debits`](kudicall_domain::wallet::entity::LedgerTransaction::total_debits)
    /// would compare the wrong number and manufacture a spurious
    /// [`AmountMismatch`](kudicall_domain::wallet::service::reconciliation::Mismatch::AmountMismatch)
    /// on every healthy withdrawal that charged a fee. What actually left for
    /// Monnify is the credit leg against the
    /// [`SettlementBank`](LedgerAccountKind::SettlementBank) account — the
    /// same figure [`WithdrawFunds`](crate::wallet::withdraw_funds::WithdrawFunds)
    /// handed [`PayoutInstruction`](kudicall_domain::wallet::service::withdrawal::PayoutInstruction).
    ///
    /// # Errors
    ///
    /// The fetch failing, or a storage error from either repository —
    /// propagated rather than caught, on the same reasoning as
    /// [`MonnifyDisbursementFetcher::fetch_by_reference`]'s own docs: a
    /// partial reconciliation pass must not report itself as a healthy one.
    /// Also [`UseCaseError`] if the settlement account cannot be found, which
    /// would mean no withdrawal could have posted in the first place.
    pub async fn execute(&self, window: Duration) -> Result<ReconciliationOutcome, UseCaseError> {
        let now = self.clock.now();
        let since = now - window;
        let mut outcome = ReconciliationOutcome::default();

        let settlement_account = self
            .ledger
            .find_platform_account(LedgerAccountKind::SettlementBank, Currency::Ngn)
            .await?
            .ok_or(DomainError::AccountNotFound)?;

        for tx in self
            .ledger
            .find_since(LedgerTransactionKind::Withdrawal, since)
            .await?
        {
            let Some(disbursed_amount) = tx
                .entries()
                .iter()
                .find(|entry| entry.account_id() == settlement_account.id())
                .map(|entry| entry.amount())
            else {
                // A withdrawal transaction with no settlement leg would be a
                // construction bug elsewhere (`WithdrawFunds` always writes
                // one) — nothing to reconcile this pass against, but not this
                // job's place to raise it.
                continue;
            };

            let provider_record = match tx.idempotency_key() {
                Some(key) => self
                    .fetcher
                    .fetch_by_reference(&key.as_uuid().to_string())
                    .await?
                    .map(|fetched| ProviderRecord {
                        status: fetched.status,
                        amount: fetched.amount,
                    }),
                // No reference means nothing could have been dispatched —
                // exactly what "the provider has no record" also means, so
                // this classifies the same way a genuine 404 would.
                None => None,
            };

            let ledger_record = LedgerRecord {
                transaction_id: tx.id(),
                status: tx.status(),
                amount: disbursed_amount,
                created_at: tx.created_at(),
            };

            if let Some(mismatch) = classify(Some(&ledger_record), provider_record.as_ref(), now) {
                let issue = ReconciliationIssue::detected(
                    ReconciliationIssueId::generate(),
                    PaymentProvider::Monnify,
                    tx.idempotency_key().map(|key| key.as_uuid().to_string()),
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

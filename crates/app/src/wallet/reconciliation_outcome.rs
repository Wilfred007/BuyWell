//! [`ReconciliationOutcome`]: the counts a reconciliation pass's caller pages
//! or logs on. Shared across every provider's reconciliation use case
//! ([`ReconcilePaystackTransactions`](crate::wallet::reconcile_paystack_transactions::ReconcilePaystackTransactions),
//! [`ReconcileMonnifyDisbursements`](crate::wallet::reconcile_monnify_disbursements::ReconcileMonnifyDisbursements))
//! so `server::http::run` can alert on both with the same severity→level
//! mapping.

use kudicall_domain::wallet::service::reconciliation::Severity;

/// One reconciliation pass's result — the counts a caller pages or logs on.
#[derive(Debug, Clone, Default)]
pub struct ReconciliationOutcome {
    /// How many mismatches of each severity were found and persisted.
    pub critical: u32,
    /// See [`Self::critical`].
    pub high: u32,
    /// See [`Self::critical`].
    pub medium: u32,
}

impl ReconciliationOutcome {
    /// Whether anything was found at all.
    pub fn is_healthy(&self) -> bool {
        self.critical == 0 && self.high == 0 && self.medium == 0
    }

    /// Tally one mismatch's severity.
    pub fn record(&mut self, severity: Severity) {
        match severity {
            Severity::Critical => self.critical += 1,
            Severity::High => self.high += 1,
            Severity::Medium => self.medium += 1,
        }
    }
}

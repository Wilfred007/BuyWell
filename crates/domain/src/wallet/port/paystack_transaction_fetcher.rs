//! The [`PaystackTransactionFetcher`] port: what Paystack says happened,
//! normalized (P9-01).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::Money;

use crate::error::DomainError;
use crate::wallet::service::reconciliation::ProviderStatus;

/// One transaction as Paystack reports it, already normalized: `domain`
/// never sees Paystack's own JSON shape or its `success`/`failed`/`abandoned`
/// vocabulary — the infra adapter owns that mapping.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FetchedTransaction {
    /// Paystack's own reference for the transaction.
    pub reference: String,
    /// Normalized settlement state.
    pub status: ProviderStatus,
    /// What Paystack says moved.
    pub amount: Money,
}

/// Fetches Paystack's own record of collection transactions, for
/// reconciliation against the ledger.
#[async_trait]
pub trait PaystackTransactionFetcher: Send + Sync {
    /// Every transaction Paystack has recorded at or after `since`.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`] — an HTTP/parse failure at the provider
    /// boundary. The caller (the reconciliation use case) treats a failure to
    /// fetch as seriously as a found mismatch: it must not run the diff
    /// against a partial or empty result and conclude the ledger is healthy.
    async fn list_since(
        &self,
        since: DateTime<Utc>,
    ) -> Result<Vec<FetchedTransaction>, DomainError>;
}

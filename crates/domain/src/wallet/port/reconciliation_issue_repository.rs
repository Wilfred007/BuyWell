//! The [`ReconciliationIssueRepository`] port: persistence for detected
//! reconciliation mismatches (P9-04).

use async_trait::async_trait;

use crate::error::DomainError;
use crate::wallet::entity::ReconciliationIssue;

/// Persistence for reconciliation issues.
///
/// Write-only, matching [`ReconciliationIssue`] itself — there is no read or
/// resolve path yet because nothing calls one today.
#[async_trait]
pub trait ReconciliationIssueRepository: Send + Sync {
    /// Record a mismatch a reconciliation pass just found.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn record(&self, issue: &ReconciliationIssue) -> Result<(), DomainError>;
}

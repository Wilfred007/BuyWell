//! The [`ReconciliationIssueId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for a reconciliation issue: one detected
    /// disagreement between a payment provider's record of a transaction and
    /// our own ledger's record of it (P9-03/04).
    ReconciliationIssueId
}

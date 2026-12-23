//! The [`TransactionStatus`] value object and its permitted transitions.

use std::fmt;

/// Where a [`LedgerTransaction`](crate::wallet::entity::LedgerTransaction) sits
/// in its lifecycle. Mirrors the Postgres `ledger_tx_status` enum.
///
/// The distinction that matters: **`Pending` entries do not count toward a
/// posted balance.** Money that has been reserved but has not left the building
/// — a withdrawal awaiting the provider, a charge awaiting a webhook — is
/// pending. It reduces the *available* balance a user may spend against
/// ([`Wallet::available_balance`](crate::wallet::entity::Wallet::available_balance))
/// without yet reducing the posted balance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TransactionStatus {
    /// Recorded, but the money has not moved for real yet.
    Pending,
    /// Final and counted. Never edited — a mistake is corrected by a
    /// compensating transaction, never by mutation.
    Posted,
    /// A pending transaction that will never post: the provider rejected it, or
    /// it expired. Archived rather than reversed, because nothing ever moved.
    Archived,
}

impl TransactionStatus {
    /// Whether entries in this status count toward the posted balance.
    pub const fn counts_toward_balance(self) -> bool {
        matches!(self, TransactionStatus::Posted)
    }

    /// Whether this is a terminal status — no further transition is permitted.
    pub const fn is_terminal(self) -> bool {
        matches!(
            self,
            TransactionStatus::Posted | TransactionStatus::Archived
        )
    }

    /// The lowercase wire form, matching the Postgres `ledger_tx_status` enum.
    pub const fn as_str(self) -> &'static str {
        match self {
            TransactionStatus::Pending => "pending",
            TransactionStatus::Posted => "posted",
            TransactionStatus::Archived => "archived",
        }
    }
}

impl fmt::Display for TransactionStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_posted_counts_toward_the_balance() {
        assert!(TransactionStatus::Posted.counts_toward_balance());
        assert!(!TransactionStatus::Pending.counts_toward_balance());
        assert!(!TransactionStatus::Archived.counts_toward_balance());
    }

    #[test]
    fn posted_and_archived_are_terminal() {
        assert!(TransactionStatus::Posted.is_terminal());
        assert!(TransactionStatus::Archived.is_terminal());
        assert!(!TransactionStatus::Pending.is_terminal());
    }

    #[test]
    fn wire_form_matches_the_postgres_enum_labels() {
        assert_eq!(TransactionStatus::Pending.as_str(), "pending");
        assert_eq!(TransactionStatus::Posted.as_str(), "posted");
        assert_eq!(TransactionStatus::Archived.as_str(), "archived");
    }
}

//! The [`LedgerTransactionKind`] value object: why a transaction exists.

use std::fmt;

/// What a [`LedgerTransaction`](crate::wallet::entity::LedgerTransaction)
/// represents. Stored as the `kind` column so finance can read the journal
/// without reverse-engineering intent from the leg shape.
///
/// This is a closed enum rather than free text on purpose: the legacy system's
/// free-text transaction types drifted into a dozen near-synonyms that no
/// report could group reliably.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LedgerTransactionKind {
    /// Money entering the system from a card or bank transfer.
    Funding,
    /// Money leaving the system to a bank account.
    Withdrawal,
    /// Money moving between two accounts inside the system.
    Transfer,
    /// A purchase: buyer debited, escrow and platform revenue credited.
    Purchase,
    /// Escrow released to a seller on delivery.
    EscrowRelease,
    /// A compensating transaction that undoes an earlier posted one.
    Reversal,
    /// A manual correction made by an operator. Always carries an initiator.
    Adjustment,
}

impl LedgerTransactionKind {
    /// The lowercase wire form stored in the `kind` column.
    pub const fn as_str(self) -> &'static str {
        match self {
            LedgerTransactionKind::Funding => "funding",
            LedgerTransactionKind::Withdrawal => "withdrawal",
            LedgerTransactionKind::Transfer => "transfer",
            LedgerTransactionKind::Purchase => "purchase",
            LedgerTransactionKind::EscrowRelease => "escrow_release",
            LedgerTransactionKind::Reversal => "reversal",
            LedgerTransactionKind::Adjustment => "adjustment",
        }
    }
}

impl fmt::Display for LedgerTransactionKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// How a transaction came to be written — the audit trail's answer to "who
/// asked for this?".
///
/// Kept beside `initiated_by` because the two answer different questions: a
/// webhook-driven transaction has no acting user, and an admin adjustment has
/// one who is not the account owner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum InitiatedVia {
    /// A user's own authenticated request.
    Api,
    /// A provider callback (Paystack/Monnify).
    Webhook,
    /// An operator acting through the admin panel.
    Admin,
    /// A background job: retries, sweeps, reconciliation.
    Scheduler,
}

impl InitiatedVia {
    /// The lowercase wire form stored in the `initiated_via` column.
    pub const fn as_str(self) -> &'static str {
        match self {
            InitiatedVia::Api => "api",
            InitiatedVia::Webhook => "webhook",
            InitiatedVia::Admin => "admin",
            InitiatedVia::Scheduler => "scheduler",
        }
    }
}

impl fmt::Display for InitiatedVia {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transaction_kind_wire_forms_are_stable_snake_case() {
        assert_eq!(LedgerTransactionKind::Funding.as_str(), "funding");
        assert_eq!(LedgerTransactionKind::Withdrawal.as_str(), "withdrawal");
        assert_eq!(LedgerTransactionKind::Transfer.as_str(), "transfer");
        assert_eq!(LedgerTransactionKind::Purchase.as_str(), "purchase");
        assert_eq!(
            LedgerTransactionKind::EscrowRelease.as_str(),
            "escrow_release"
        );
        assert_eq!(LedgerTransactionKind::Reversal.as_str(), "reversal");
        assert_eq!(LedgerTransactionKind::Adjustment.as_str(), "adjustment");
    }

    #[test]
    fn initiated_via_wire_forms_are_stable() {
        assert_eq!(InitiatedVia::Api.as_str(), "api");
        assert_eq!(InitiatedVia::Webhook.as_str(), "webhook");
        assert_eq!(InitiatedVia::Admin.as_str(), "admin");
        assert_eq!(InitiatedVia::Scheduler.as_str(), "scheduler");
    }
}

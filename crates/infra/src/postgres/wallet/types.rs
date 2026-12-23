//! Database-facing enum types for the ledger, and the conversions to and from
//! the domain's value objects.
//!
//! The ledger's Postgres columns are native enum types (arch-ref §4.3), so a
//! bind needs a Rust type that declares which Postgres type it is. These are
//! that declaration and nothing more: no behaviour, no invariants, one variant
//! per label. The domain's value objects stay where they belong.
//!
//! Every conversion is total in both directions and exhaustively matched, so
//! adding a variant on either side fails to compile rather than falling through
//! to a wrong default.

use kudicall_domain::wallet::value_object::{
    EntryDirection, InitiatedVia, LedgerAccountKind, LedgerTransactionKind, TransactionStatus,
};

/// The `ledger_account_kind` Postgres enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "ledger_account_kind", rename_all = "snake_case")]
pub enum DbAccountKind {
    /// A user's wallet.
    UserWallet,
    /// Funds held pending an order's completion.
    Escrow,
    /// Fees and commission the platform has earned.
    PlatformRevenue,
    /// Money in transit at a card processor.
    PaymentGateway,
    /// Money in transit at the settlement bank.
    SettlementBank,
}

impl From<LedgerAccountKind> for DbAccountKind {
    fn from(kind: LedgerAccountKind) -> Self {
        match kind {
            LedgerAccountKind::UserWallet => DbAccountKind::UserWallet,
            LedgerAccountKind::Escrow => DbAccountKind::Escrow,
            LedgerAccountKind::PlatformRevenue => DbAccountKind::PlatformRevenue,
            LedgerAccountKind::PaymentGateway => DbAccountKind::PaymentGateway,
            LedgerAccountKind::SettlementBank => DbAccountKind::SettlementBank,
        }
    }
}

impl From<DbAccountKind> for LedgerAccountKind {
    fn from(kind: DbAccountKind) -> Self {
        match kind {
            DbAccountKind::UserWallet => LedgerAccountKind::UserWallet,
            DbAccountKind::Escrow => LedgerAccountKind::Escrow,
            DbAccountKind::PlatformRevenue => LedgerAccountKind::PlatformRevenue,
            DbAccountKind::PaymentGateway => LedgerAccountKind::PaymentGateway,
            DbAccountKind::SettlementBank => LedgerAccountKind::SettlementBank,
        }
    }
}

/// The `entry_direction` Postgres enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "entry_direction", rename_all = "snake_case")]
pub enum DbEntryDirection {
    /// Left side.
    Debit,
    /// Right side.
    Credit,
}

impl From<EntryDirection> for DbEntryDirection {
    fn from(direction: EntryDirection) -> Self {
        match direction {
            EntryDirection::Debit => DbEntryDirection::Debit,
            EntryDirection::Credit => DbEntryDirection::Credit,
        }
    }
}

impl From<DbEntryDirection> for EntryDirection {
    fn from(direction: DbEntryDirection) -> Self {
        match direction {
            DbEntryDirection::Debit => EntryDirection::Debit,
            DbEntryDirection::Credit => EntryDirection::Credit,
        }
    }
}

/// The `ledger_tx_status` Postgres enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "ledger_tx_status", rename_all = "snake_case")]
pub enum DbTransactionStatus {
    /// Recorded, not yet moved.
    Pending,
    /// Money has moved.
    Posted,
    /// Abandoned before posting.
    Archived,
}

impl From<TransactionStatus> for DbTransactionStatus {
    fn from(status: TransactionStatus) -> Self {
        match status {
            TransactionStatus::Pending => DbTransactionStatus::Pending,
            TransactionStatus::Posted => DbTransactionStatus::Posted,
            TransactionStatus::Archived => DbTransactionStatus::Archived,
        }
    }
}

impl From<DbTransactionStatus> for TransactionStatus {
    fn from(status: DbTransactionStatus) -> Self {
        match status {
            DbTransactionStatus::Pending => TransactionStatus::Pending,
            DbTransactionStatus::Posted => TransactionStatus::Posted,
            DbTransactionStatus::Archived => TransactionStatus::Archived,
        }
    }
}

/// The `ledger_tx_kind` Postgres enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "ledger_tx_kind", rename_all = "snake_case")]
pub enum DbTransactionKind {
    /// Money entering the platform.
    Funding,
    /// Money leaving to a bank account.
    Withdrawal,
    /// Money moving between two wallets.
    Transfer,
    /// A purchase splitting into escrow and revenue.
    Purchase,
    /// Escrow released to a seller.
    EscrowRelease,
    /// A compensating transaction.
    Reversal,
    /// A manual correction.
    Adjustment,
}

impl From<LedgerTransactionKind> for DbTransactionKind {
    fn from(kind: LedgerTransactionKind) -> Self {
        match kind {
            LedgerTransactionKind::Funding => DbTransactionKind::Funding,
            LedgerTransactionKind::Withdrawal => DbTransactionKind::Withdrawal,
            LedgerTransactionKind::Transfer => DbTransactionKind::Transfer,
            LedgerTransactionKind::Purchase => DbTransactionKind::Purchase,
            LedgerTransactionKind::EscrowRelease => DbTransactionKind::EscrowRelease,
            LedgerTransactionKind::Reversal => DbTransactionKind::Reversal,
            LedgerTransactionKind::Adjustment => DbTransactionKind::Adjustment,
        }
    }
}

impl From<DbTransactionKind> for LedgerTransactionKind {
    fn from(kind: DbTransactionKind) -> Self {
        match kind {
            DbTransactionKind::Funding => LedgerTransactionKind::Funding,
            DbTransactionKind::Withdrawal => LedgerTransactionKind::Withdrawal,
            DbTransactionKind::Transfer => LedgerTransactionKind::Transfer,
            DbTransactionKind::Purchase => LedgerTransactionKind::Purchase,
            DbTransactionKind::EscrowRelease => LedgerTransactionKind::EscrowRelease,
            DbTransactionKind::Reversal => LedgerTransactionKind::Reversal,
            DbTransactionKind::Adjustment => LedgerTransactionKind::Adjustment,
        }
    }
}

/// The `initiated_via` Postgres enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "initiated_via", rename_all = "snake_case")]
pub enum DbInitiatedVia {
    /// A client request.
    Api,
    /// A provider callback.
    Webhook,
    /// An operator action.
    Admin,
    /// A background job.
    Scheduler,
}

impl From<InitiatedVia> for DbInitiatedVia {
    fn from(via: InitiatedVia) -> Self {
        match via {
            InitiatedVia::Api => DbInitiatedVia::Api,
            InitiatedVia::Webhook => DbInitiatedVia::Webhook,
            InitiatedVia::Admin => DbInitiatedVia::Admin,
            InitiatedVia::Scheduler => DbInitiatedVia::Scheduler,
        }
    }
}

impl From<DbInitiatedVia> for InitiatedVia {
    fn from(via: DbInitiatedVia) -> Self {
        match via {
            DbInitiatedVia::Api => InitiatedVia::Api,
            DbInitiatedVia::Webhook => InitiatedVia::Webhook,
            DbInitiatedVia::Admin => InitiatedVia::Admin,
            DbInitiatedVia::Scheduler => InitiatedVia::Scheduler,
        }
    }
}

/// The `idempotency_status` Postgres enum.
///
/// No domain counterpart: [`IdempotencyOutcome`] describes what a *caller*
/// learns, which is a wider question than what a row stores — `Started`,
/// `InProgress` and `Conflict` are all read off the same `in_progress` row
/// depending on who is asking and with what fingerprint.
///
/// [`IdempotencyOutcome`]: kudicall_domain::wallet::port::IdempotencyOutcome
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "idempotency_status", rename_all = "snake_case")]
pub enum DbIdempotencyStatus {
    /// Claimed, still running.
    InProgress,
    /// Completed; the stored response is replayed to retries.
    Succeeded,
    /// Attempted and failed with no money moved; safe to retry.
    Failed,
}

/// The `outbox_status` Postgres enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, sqlx::Type)]
#[sqlx(type_name = "outbox_status", rename_all = "snake_case")]
pub enum DbOutboxStatus {
    /// Waiting to be claimed.
    Pending,
    /// Delivered.
    Dispatched,
    /// An attempt failed; another is due at `next_attempt_at`.
    Failed,
    /// Attempts exhausted. Nobody will try again — this is an alert.
    Dead,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_kinds_round_trip() {
        for kind in [
            LedgerAccountKind::UserWallet,
            LedgerAccountKind::Escrow,
            LedgerAccountKind::PlatformRevenue,
            LedgerAccountKind::PaymentGateway,
            LedgerAccountKind::SettlementBank,
        ] {
            assert_eq!(LedgerAccountKind::from(DbAccountKind::from(kind)), kind);
        }
    }

    #[test]
    fn transaction_kinds_round_trip() {
        for kind in [
            LedgerTransactionKind::Funding,
            LedgerTransactionKind::Withdrawal,
            LedgerTransactionKind::Transfer,
            LedgerTransactionKind::Purchase,
            LedgerTransactionKind::EscrowRelease,
            LedgerTransactionKind::Reversal,
            LedgerTransactionKind::Adjustment,
        ] {
            assert_eq!(
                LedgerTransactionKind::from(DbTransactionKind::from(kind)),
                kind
            );
        }
    }

    #[test]
    fn statuses_directions_and_channels_round_trip() {
        for status in [
            TransactionStatus::Pending,
            TransactionStatus::Posted,
            TransactionStatus::Archived,
        ] {
            assert_eq!(
                TransactionStatus::from(DbTransactionStatus::from(status)),
                status
            );
        }
        for direction in [EntryDirection::Debit, EntryDirection::Credit] {
            assert_eq!(
                EntryDirection::from(DbEntryDirection::from(direction)),
                direction
            );
        }
        for via in [
            InitiatedVia::Api,
            InitiatedVia::Webhook,
            InitiatedVia::Admin,
            InitiatedVia::Scheduler,
        ] {
            assert_eq!(InitiatedVia::from(DbInitiatedVia::from(via)), via);
        }
    }
}

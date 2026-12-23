//! The [`LedgerRepository`] port: append balanced transactions, read balances,
//! and look accounts up.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{Currency, IdempotencyKey, LedgerAccountId, LedgerTransactionId, Money};

use crate::error::DomainError;
use crate::wallet::entity::{LedgerAccount, LedgerTransaction};
use crate::wallet::value_object::{LedgerAccountKind, LedgerTransactionKind};

/// Persistence for the ledger itself.
///
/// Every method speaks domain types. An implementation maps `sqlx::Error` to
/// [`DomainError::Storage`] at its own boundary — a SQLSTATE reaching a caller
/// would be a layering violation.
///
/// # What implementations must guarantee
///
/// - [`append`](Self::append) writes **all** legs or none. A partially written
///   transaction is an unbalanced ledger.
/// - `append` rejects an unbalanced entry set rather than persisting it. The
///   type system already makes one unconstructible in Rust; the database keeps
///   its own deferred constraint trigger, because the database is also written
///   to by migrations and operators.
/// - [`balance`](Self::balance) counts **posted** transactions only. Pending
///   ones have not moved money yet.
///
/// # What this port deliberately does not do
///
/// It has no `begin`/`commit`, no row locks, and no "for update" variants. Money
/// paths need a lock taken before a balance check and held to `COMMIT`, which
/// means the unit of work spans several ports at once. That transactional
/// surface arrives in O3 with its first real caller (P7-08), where the shape can
/// be driven by the withdrawal path rather than guessed at here.
#[async_trait]
pub trait LedgerRepository: Send + Sync {
    /// Append a balanced transaction and all of its entries.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`] on an adapter failure;
    /// [`DomainError::UnbalancedTransaction`] if the implementation's own check
    /// rejects the set.
    async fn append(&self, transaction: &LedgerTransaction) -> Result<(), DomainError>;

    /// Fetch a transaction and its entries.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`], or any invariant failure if the stored row no
    /// longer satisfies them.
    async fn find(&self, id: LedgerTransactionId)
        -> Result<Option<LedgerTransaction>, DomainError>;

    /// Find the transaction a given idempotency key already produced.
    ///
    /// This is the ledger-level safety net beneath
    /// [`IdempotencyStore`](crate::wallet::port::IdempotencyStore): if the
    /// application layer has a bug, the unique index on
    /// `ledger_transactions.idempotency_key` still stops a second movement.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn find_by_idempotency_key(
        &self,
        key: IdempotencyKey,
    ) -> Result<Option<LedgerTransaction>, DomainError>;

    /// The posted balance of an account.
    ///
    /// Implementations read the snapshot and add the entries after its
    /// high-water mark, so a stale snapshot still yields the right answer.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`], or [`DomainError::AccountNotFound`].
    async fn balance(&self, account_id: LedgerAccountId) -> Result<Money, DomainError>;

    /// The posted balance recomputed from every entry, ignoring the snapshot.
    ///
    /// Deliberately separate from [`balance`](Self::balance) and deliberately
    /// slow: this is what reconciliation compares the snapshot against. If the
    /// two ever disagree, the snapshot is wrong and someone must be paged.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`], or [`DomainError::AccountNotFound`].
    async fn recompute_balance(&self, account_id: LedgerAccountId) -> Result<Money, DomainError>;

    /// Fetch a ledger account.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn find_account(
        &self,
        account_id: LedgerAccountId,
    ) -> Result<Option<LedgerAccount>, DomainError>;

    /// Fetch the platform account of a kind and currency — escrow, revenue,
    /// gateway, or settlement.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`], or [`DomainError::UnexpectedAccountKind`] if
    /// asked for a user-owned kind, which has no single platform instance.
    async fn find_platform_account(
        &self,
        kind: LedgerAccountKind,
        currency: Currency,
    ) -> Result<Option<LedgerAccount>, DomainError>;

    /// Every transaction of `kind` created at or after `since` — reconciliation's
    /// own read (P9-01/02): the set a provider fetch is diffed against to find
    /// what the ledger has that the provider never mentioned.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn find_since(
        &self,
        kind: LedgerTransactionKind,
        since: DateTime<Utc>,
    ) -> Result<Vec<LedgerTransaction>, DomainError>;
}

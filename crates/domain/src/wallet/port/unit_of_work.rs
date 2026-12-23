//! The wallet unit of work: the transactional surface every money movement runs
//! inside.
//!
//! # Why this exists separately from the repositories
//!
//! [`LedgerRepository`](crate::wallet::port::LedgerRepository) and
//! [`WalletRepository`](crate::wallet::port::WalletRepository) are the
//! non-transactional read and append surface — fine for a balance query, wrong
//! for a movement. A movement must lock, check, write entries, update snapshots
//! and record its idempotency claim as **one commit**. Split across autonomous
//! repository calls, a crash between any two of them leaves the books
//! inconsistent in a way no later read can distinguish from a legitimate state.
//!
//! O1 deliberately left this port undefined so its first real caller could shape
//! it. That caller is `TransferFunds`, and the shape below is what a transfer
//! actually needs. `WithdrawFunds` then added exactly one method —
//! [`enqueue_outbox`](WalletTx::enqueue_outbox) — for the same reason, when it
//! was the one asking.
//!
//! # The two orderings that matter
//!
//! 1. **Lock before check.** Read a balance without holding the snapshot row and
//!    two concurrent withdrawals can both see enough money.
//! 2. **Lock in canonical order.** Two transfers between the same pair of
//!    accounts in opposite directions will deadlock unless every caller takes
//!    the rows in the same order. [`lock_snapshots`](WalletTx::lock_snapshots)
//!    takes them all at once and sorts, so a caller cannot get it wrong by
//!    locking one and then the other.
//!
//! No method here takes or returns "now". Time is injected into the use case
//! (`Clock` in `common`) and passed to the entities that need it; an adapter
//! reading its own clock would make a movement's timestamps untestable and
//! could disagree with the entity that produced them.

use kudicall_common::{
    Currency, IdempotencyKey, LedgerAccountId, LedgerTransactionId, Money, UserId,
};

use crate::error::DomainError;
use crate::wallet::entity::{BalanceSnapshot, LedgerAccount, LedgerTransaction, Wallet};
use crate::wallet::port::{CachedResponse, IdempotencyOutcome, OutboxMessage, RequestFingerprint};
use crate::wallet::value_object::LedgerAccountKind;

/// Opens wallet transactions.
#[async_trait::async_trait]
pub trait WalletUnitOfWork: Send + Sync {
    /// Begin a transaction and return its handle. The transaction is live until
    /// the handle is committed or dropped.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn begin(&self) -> Result<Box<dyn WalletTx>, DomainError>;
}

/// A live wallet transaction. Every operation runs inside one database
/// transaction; [`commit`](WalletTx::commit) finalises it, and dropping the
/// handle without committing rolls the whole movement back.
#[async_trait::async_trait]
pub trait WalletTx: Send {
    /// Claim an idempotency key **inside this transaction**.
    ///
    /// Claiming here rather than beforehand is what makes a movement
    /// exactly-once against a single commit: if anything later fails, the claim
    /// rolls back with the entries, so the client's retry gets
    /// [`Started`](IdempotencyOutcome::Started) instead of being told the
    /// request is still in flight for the next twenty-four hours — while no
    /// money ever moved.
    ///
    /// The cost is that a genuinely concurrent duplicate blocks on the unique
    /// index until the first commit, rather than being refused instantly. That
    /// is the right trade: a brief wait, then a correct answer.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn claim_idempotency(
        &mut self,
        user_id: UserId,
        key: IdempotencyKey,
        endpoint: &str,
        fingerprint: &RequestFingerprint,
    ) -> Result<IdempotencyOutcome, DomainError>;

    /// Record the response a later retry must replay, in this transaction.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn complete_idempotency(
        &mut self,
        user_id: UserId,
        key: IdempotencyKey,
        response: CachedResponse,
    ) -> Result<(), DomainError>;

    /// Find a user's wallet in a currency.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn find_wallet(
        &mut self,
        user_id: UserId,
        currency: Currency,
    ) -> Result<Option<Wallet>, DomainError>;

    /// Open a wallet, its ledger account and its opening snapshot together.
    ///
    /// Called when money arrives for someone who has never held any. All three
    /// rows are written inside the movement's own transaction, so a recipient's
    /// wallet cannot exist without the credit that created it, or vice versa.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`], including the unique violation if a concurrent
    /// caller opened the same wallet first.
    async fn open_wallet(
        &mut self,
        wallet: &Wallet,
        account: &LedgerAccount,
    ) -> Result<(), DomainError>;

    /// Load a ledger account within this transaction.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn find_account(
        &mut self,
        account_id: LedgerAccountId,
    ) -> Result<Option<LedgerAccount>, DomainError>;

    /// Find the single platform account of a kind and currency — the escrow
    /// pool, the revenue account, the gateway, or the settlement float.
    ///
    /// There is exactly one of each per currency (seeded by migration), which is
    /// what makes this a lookup rather than a choice.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`], or [`DomainError::UnexpectedAccountKind`] if
    /// asked for a user-owned kind, which has no single platform instance.
    async fn find_platform_account(
        &mut self,
        kind: LedgerAccountKind,
        currency: Currency,
    ) -> Result<Option<LedgerAccount>, DomainError>;

    /// Lock the balance snapshots of every account this movement touches, and
    /// return them.
    ///
    /// **Implementations must sort by account id before locking** and must take
    /// every row in one statement. This is the canonical lock ordering that
    /// stops two opposite transfers between the same pair of wallets from
    /// deadlocking — a known defect in the historical codebase, not a
    /// hypothetical one.
    ///
    /// The returned snapshots are in the same sorted order, not the order asked
    /// for; callers match them by [`account_id`](BalanceSnapshot::account_id).
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`], or [`DomainError::AccountNotFound`] if any
    /// account has no snapshot row to lock.
    async fn lock_snapshots(
        &mut self,
        account_ids: &[LedgerAccountId],
    ) -> Result<Vec<BalanceSnapshot>, DomainError>;

    /// The total of debits against this account belonging to transactions that
    /// are still pending — money already claimed but not yet moved.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn pending_debits(&mut self, account_id: LedgerAccountId) -> Result<Money, DomainError>;

    /// Append a balanced transaction and all of its legs.
    ///
    /// Returns the sequence number assigned to each entry, **in the same order
    /// as [`LedgerTransaction::entries`]**, so the caller can advance each
    /// affected snapshot's high-water mark without guessing which row got which
    /// sequence.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`], or [`DomainError::UnbalancedTransaction`] if the
    /// database's own balancing check rejects the set.
    async fn append(&mut self, transaction: &LedgerTransaction) -> Result<Vec<u64>, DomainError>;

    /// Persist a snapshot's advanced balance and high-water mark.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`], including the non-negative rule when a wallet
    /// or escrow balance would go below zero — the database's second opinion on
    /// a check the domain has already made.
    async fn save_snapshot(&mut self, snapshot: &BalanceSnapshot) -> Result<(), DomainError>;

    /// Load and lock a previously-appended transaction by id, for a caller
    /// resuming it later — `HandleMonnifyWebhook` settling or failing a
    /// withdrawal `WithdrawFunds` debited in an earlier, separate transaction.
    ///
    /// Unlike [`append`](Self::append), this does not assign new sequence
    /// numbers — the entries already have the ones assigned when they were
    /// first appended, since `ledger_entries` rows are immutable. Returns them
    /// **in the same order as [`LedgerTransaction::entries`]**, exactly the
    /// contract `append` documents, so a caller advancing snapshots after a
    /// settle can reuse the identical loop shape a caller advancing them after
    /// an append already uses.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn find_transaction_for_update(
        &mut self,
        id: LedgerTransactionId,
    ) -> Result<Option<(LedgerTransaction, Vec<u64>)>, DomainError>;

    /// Persist a transaction's current status (and `posted_at`, if posted)
    /// back to a row [`append`](Self::append) already wrote.
    ///
    /// This is the write half of [`find_transaction_for_update`](Self::find_transaction_for_update):
    /// the domain mutates a loaded [`LedgerTransaction`] in place
    /// (`post`/`archive`), and this is what makes that mutation durable. It
    /// never touches entries — those are immutable from the moment they are
    /// appended — only the status lifecycle column(s).
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`], or [`DomainError::InvalidStatusTransition`] if
    /// the row this transaction names is no longer in the state the caller's
    /// mutation assumed (e.g. another caller already posted or archived it —
    /// [`find_transaction_for_update`](Self::find_transaction_for_update)'s
    /// row lock is what should make this unreachable in practice, but the
    /// adapter must not trust that from the outside).
    async fn save_transaction_status(
        &mut self,
        transaction: &LedgerTransaction,
    ) -> Result<(), DomainError>;

    /// Queue a side effect **inside this transaction**, so it commits with the
    /// ledger entries or not at all.
    ///
    /// This is the method the module documentation above said `WithdrawFunds`
    /// would add, and the reason it is here rather than on
    /// [`Outbox`](crate::wallet::port::Outbox) is the one that matters: the
    /// standalone port takes `&self`, so an adapter implementing it holds its
    /// own connection and cannot enlist in a transaction it was not given. A
    /// payout enqueued that way would commit independently of the debit, which
    /// is exactly the split the outbox pattern exists to prevent — a payout
    /// instruction surviving a rolled-back debit is money sent against a wallet
    /// that was never charged.
    ///
    /// `Outbox` keeps the worker-side methods (claim, mark dispatched, failed,
    /// dead); those run in their own transactions and are right where they are.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn enqueue_outbox(&mut self, message: &OutboxMessage) -> Result<(), DomainError>;

    /// Commit the movement, consuming the handle.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`], or [`DomainError::UnbalancedTransaction`] when
    /// the deferred balancing trigger fires at `COMMIT`.
    async fn commit(self: Box<Self>) -> Result<(), DomainError>;
}

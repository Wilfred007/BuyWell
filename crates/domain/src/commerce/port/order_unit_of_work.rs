//! The order unit of work: the transactional surface `PlaceOrder`,
//! `ConfirmDelivery`, and `CancelOrder` run inside.
//!
//! # Why this duplicates part of `WalletTx`'s shape
//!
//! `crates/domain/src/wallet/port/unit_of_work.rs` already has a
//! `WalletUnitOfWork`/`WalletTx` pair covering exactly this kind of
//! lock-check-write-commit sequence — and `find_platform_account`,
//! `lock_snapshots`, and `pending_debits` below look just like its methods,
//! deliberately. They are **not the same trait** because they cannot be: a
//! `Box<dyn WalletTx>` and a `Box<dyn OrderTx>` would be two independent
//! `sqlx::Transaction`s if commerce simply called into wallet's port, which
//! defeats the one-transaction requirement this whole port exists to satisfy
//! (order write + ledger write + escrow write, atomically). The alternative —
//! making `WalletUnitOfWork` itself aware of `Order` — would put commerce
//! knowledge inside the wallet bounded context, backwards from every other
//! dependency in this codebase. So `OrderTx` is shaped for its own callers,
//! the same way `WalletTx`'s own doc comment says a UoW port should be; its
//! infra implementation is free to share private SQL helpers with the wallet
//! infra adapter (same tables), even though the trait surface does not.
//!
//! Spec: `artifacts/specs/2026-08-17-commerce-order-cart-escrow.md` §3.

use std::collections::HashMap;

use kudicall_common::{
    Currency, IdempotencyKey, LedgerAccountId, Money, OrderId, ProductId, StoreId, UserId,
};

use crate::commerce::entity::Order;
use crate::commerce::value_object::{OrderStatus, Price, TeamRole};
use crate::error::DomainError;
use crate::wallet::entity::{BalanceSnapshot, LedgerAccount, LedgerTransaction};
use crate::wallet::port::{CachedResponse, IdempotencyOutcome, RequestFingerprint};
use crate::wallet::value_object::LedgerAccountKind;

/// Opens order transactions.
#[async_trait::async_trait]
pub trait OrderUnitOfWork: Send + Sync {
    /// Begin a transaction and return its handle. The transaction is live
    /// until the handle is committed or dropped.
    async fn begin(&self) -> Result<Box<dyn OrderTx>, DomainError>;
}

/// A live order transaction. Every operation — the idempotency claim, every
/// account lock, every ledger write, every order write, and the cart clear on
/// checkout — runs inside one database transaction; `commit` finalises it,
/// dropping without commit rolls back.
#[async_trait::async_trait]
pub trait OrderTx: Send {
    /// Claim `key` for this actor and endpoint, inside this transaction —
    /// same reasoning as `WalletTx::claim_idempotency`: if anything later
    /// fails, the claim rolls back with everything else, so a retry sees
    /// [`Started`](IdempotencyOutcome::Started) rather than a stuck
    /// in-flight claim. Reuses the same `idempotency_keys` table `WalletTx`
    /// does, under a distinct `endpoint` per use case.
    async fn claim_idempotency(
        &mut self,
        actor: UserId,
        key: IdempotencyKey,
        endpoint: &str,
        fingerprint: &RequestFingerprint,
    ) -> Result<IdempotencyOutcome, DomainError>;

    /// Record the response a later retry must replay, in this transaction.
    /// There is no separate "fail" method — mirroring `WalletTx`, a use case
    /// that hits an error simply drops the transaction, and the claim rolls
    /// back along with everything else.
    async fn complete_idempotency(
        &mut self,
        actor: UserId,
        key: IdempotencyKey,
        response: CachedResponse,
    ) -> Result<(), DomainError>;

    /// Look up the current name, price, and owning store for each of `ids`.
    /// Missing ids are simply absent from the result — the caller (checkout)
    /// treats an unresolved id as `ProductNotFound`.
    async fn find_product_prices(
        &mut self,
        ids: &[ProductId],
    ) -> Result<HashMap<ProductId, (String, Price, StoreId)>, DomainError>;

    /// Find a user's wallet ledger account in `currency`, if they have one.
    async fn find_wallet_account(
        &mut self,
        user: UserId,
        currency: Currency,
    ) -> Result<Option<LedgerAccount>, DomainError>;

    /// Find the platform account of `kind` in `currency` (escrow, platform
    /// revenue), if seeded.
    async fn find_platform_account(
        &mut self,
        kind: LedgerAccountKind,
        currency: Currency,
    ) -> Result<Option<LedgerAccount>, DomainError>;

    /// Lock every listed account's balance snapshot for update. Implementers
    /// must sort `accounts` before locking (the canonical lock
    /// ordering) so two callers locking the same set in different orders
    /// cannot deadlock.
    async fn lock_snapshots(
        &mut self,
        accounts: &[LedgerAccountId],
    ) -> Result<Vec<BalanceSnapshot>, DomainError>;

    /// Sum of this account's pending (not-yet-posted) debits, for a
    /// sufficiency check against available (not merely posted) balance.
    async fn pending_debits(&mut self, account: LedgerAccountId) -> Result<Money, DomainError>;

    /// Write a posted ledger transaction's entries, returning each entry's
    /// storage sequence number in the same order as
    /// `transaction.entries()` — the caller pairs sequence with entry to
    /// call [`Self::save_snapshot`] once per touched account. Mirrors
    /// `WalletTx::append` exactly: the non-negative-balance invariant check
    /// stays in the app layer (`non_negative::check`), not hidden in infra,
    /// same as every other money movement in this codebase.
    async fn append(&mut self, transaction: &LedgerTransaction) -> Result<Vec<u64>, DomainError>;

    /// Persist an updated balance snapshot, within this transaction.
    async fn save_snapshot(&mut self, snapshot: &BalanceSnapshot) -> Result<(), DomainError>;

    /// Insert a newly placed order and its line items.
    async fn create_order(&mut self, order: &Order) -> Result<(), DomainError>;

    /// Load an order with `SELECT ... FOR UPDATE`, so a concurrent confirm
    /// and cancel on the same order cannot both see it as `Placed`.
    async fn find_order_for_update(&mut self, id: OrderId) -> Result<Option<Order>, DomainError>;

    /// Update an order's status (and `updated_at`) after a transition.
    async fn update_order_status(
        &mut self,
        id: OrderId,
        status: OrderStatus,
    ) -> Result<(), DomainError>;

    /// The acting user's team role on `store`, if they hold one — the
    /// seller-side authorization check for `CancelOrder`.
    async fn find_store_membership(
        &mut self,
        store: StoreId,
        user: UserId,
    ) -> Result<Option<TeamRole>, DomainError>;

    /// Empty the buyer's cart after a successful checkout, in this same
    /// transaction — see this module's doc comment on why this lives here
    /// rather than on `CartRepository`.
    async fn clear_cart(&mut self, buyer: UserId) -> Result<(), DomainError>;

    /// Commit the transaction, consuming the handle.
    async fn commit(self: Box<Self>) -> Result<(), DomainError>;
}

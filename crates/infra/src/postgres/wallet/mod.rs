//! Postgres money adapters, and the proof that the schema behind them refuses
//! an invalid state.
//!
//! The constraints, rules and deferred triggers added by the `20260809*`
//! migrations are exercised against a real database rather than assumed.
//!
//! Two surfaces live here, and the difference matters. The repositories and the
//! standalone idempotency store answer questions and append; a money *movement*
//! runs through [`PgWalletUnitOfWork`], which holds one transaction across the
//! claim, the lock, the entries and the snapshots.
//!
//! `idempotency_store` and `types` are `pub(crate)`, not private — the same
//! `idempotency_keys`/`ledger_*` tables and their native enum wire forms are
//! what `crate::postgres::commerce::PgOrderTx` writes to for `PlaceOrder`/
//! `ConfirmDelivery`/`CancelOrder`, so it reuses these functions and types
//! rather than duplicating the claim/classify/complete SQL and the
//! enum-conversion boilerplate a second time.

mod consistency;
mod funding_intent_repository;
pub(crate) mod idempotency_store;
mod ledger_repository;
mod outbox;
mod reconciliation_issue_repository;
mod stellar_funding_intents;
mod stellar_observed_payment_store;
mod stellar_payout_envelope_store;
mod stellar_watcher_cursor_store;
pub(crate) mod types;
mod unit_of_work;
mod wallet_repository;
mod webhook_event_store;

pub use consistency::{
    negative_protected_balances, run_consistency_check, snapshot_drift,
    unbalanced_posted_transactions, ConsistencyReport, NegativeBalance, SnapshotDrift,
    UnbalancedTransaction,
};
pub use funding_intent_repository::PgFundingIntentRepository;
pub use idempotency_store::PgIdempotencyStore;
pub use ledger_repository::PgLedgerRepository;
pub use outbox::{ClaimedMessage, PgOutbox};
pub use reconciliation_issue_repository::PgReconciliationIssueRepository;
pub use stellar_funding_intents::PgStellarFundingIntents;
pub use stellar_observed_payment_store::PgStellarObservedPaymentStore;
pub use stellar_payout_envelope_store::PgStellarPayoutEnvelopeStore;
pub use stellar_watcher_cursor_store::PgStellarWatcherCursorStore;
pub use unit_of_work::PgWalletUnitOfWork;
pub use wallet_repository::PgWalletRepository;
pub use webhook_event_store::PgWebhookEventStore;

#[cfg(test)]
mod consistency_tests;
#[cfg(test)]
mod idempotency_tests;
#[cfg(test)]
mod outbox_tests;
#[cfg(test)]
mod reconciliation_issue_repository_tests;
#[cfg(test)]
mod repository_tests;
#[cfg(test)]
mod schema_tests;
#[cfg(test)]
mod stellar_adapters_tests;
#[cfg(test)]
mod stellar_schema_tests;
#[cfg(test)]
mod unit_of_work_tests;
#[cfg(test)]
mod webhook_tests;

use chrono::{DateTime, Utc};
use kudicall_common::{Currency, LedgerAccountId, Money};
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::entity::BalanceSnapshot;
use rust_decimal::Decimal;

/// SQLSTATE `check_violation`. Raised by the deferred balancing trigger at
/// `COMMIT`, and by the snapshot non-negative trigger on write.
pub(super) const CHECK_VIOLATION: &str = "23514";

/// Turn a stored currency code into the domain value object.
pub(super) fn parse_currency(code: &str) -> Result<Currency, DomainError> {
    code.parse()
        .map_err(|_| DomainError::Storage(format!("unknown stored currency code: {code}")))
}

/// Rebuild a snapshot, rejecting a stored sequence that cannot be a sequence.
///
/// The column is `BIGINT CHECK (>= 0)`, so the conversion cannot fail against a
/// sound database. It is checked rather than cast because a silent wrap on a
/// high-water mark would make a replayed entry look new.
pub(super) fn snapshot_from_row(
    account_id: LedgerAccountId,
    balance: Decimal,
    last_entry_seq: i64,
    updated_at: DateTime<Utc>,
    currency: Currency,
) -> Result<BalanceSnapshot, DomainError> {
    let seq = u64::try_from(last_entry_seq)
        .map_err(|_| DomainError::Storage("negative stored entry sequence".to_string()))?;

    Ok(BalanceSnapshot::from_stored(
        account_id,
        Money::new(balance, currency)?,
        seq,
        updated_at,
    ))
}

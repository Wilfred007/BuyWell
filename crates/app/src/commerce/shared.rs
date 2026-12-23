//! Pieces every commerce money use case needs: applying a posted transaction
//! to its accounts' snapshots, and encoding the receipt a retry replays.
//!
//! Mirrors `crate::wallet::shared` — same reasoning: these are `pub(crate)`
//! because they are not a public API, they are the parts of the movement
//! recipe that would otherwise be copied into `PlaceOrder`, `ConfirmDelivery`,
//! and `CancelOrder` and drift apart, which for money means disagreement
//! about what "the same request" means.

use kudicall_common::LedgerAccountId;
use kudicall_domain::commerce::OrderTx;
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::entity::{BalanceSnapshot, LedgerAccount, LedgerTransaction};
use kudicall_domain::wallet::invariant::non_negative;
use kudicall_domain::wallet::port::CachedResponse;
use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::error::UseCaseError;

/// Fold a posted transaction's entries into the snapshots of the accounts it
/// names, locking them first, and hand back the locked snapshots — a caller
/// that needs the resulting balance of one of its own accounts (for a
/// receipt field or a realtime event) picks it out with [`snapshot_for`]
/// rather than re-reading. `accounts` need not be fixed-size — `PlaceOrder`
/// and `CancelOrder` touch three (buyer, escrow, revenue), `ConfirmDelivery`
/// touches two (escrow, seller) — unlike `crate::wallet::shared::
/// apply_to_snapshots`, which only ever had three-account callers.
pub(crate) async fn apply_to_snapshots(
    tx: &mut Box<dyn OrderTx>,
    transaction: &LedgerTransaction,
    sequences: Vec<u64>,
    accounts: &[&LedgerAccount],
    now: chrono::DateTime<chrono::Utc>,
) -> Result<Vec<BalanceSnapshot>, UseCaseError> {
    let account_ids: Vec<LedgerAccountId> = accounts.iter().map(|account| account.id()).collect();
    let mut snapshots = tx.lock_snapshots(&account_ids).await?;

    for (entry, seq) in transaction.entries().iter().zip(sequences) {
        let account = *accounts
            .iter()
            .find(|account| account.id() == entry.account_id())
            .ok_or(DomainError::AccountNotFound)?;
        let effect = account.signed_effect(entry.direction(), entry.amount())?;
        let snapshot = snapshots
            .iter_mut()
            .find(|snapshot| snapshot.account_id() == entry.account_id())
            .ok_or(DomainError::AccountNotFound)?;

        non_negative::check(account, snapshot.balance(), effect)?;
        snapshot.apply(seq, effect, now)?;
        tx.save_snapshot(snapshot).await?;
    }

    Ok(snapshots)
}

/// Pick one account's snapshot out of the set [`apply_to_snapshots`] locked.
/// Mirrors `crate::wallet::shared::snapshot_for`.
pub(crate) fn snapshot_for(
    snapshots: &[BalanceSnapshot],
    account_id: LedgerAccountId,
) -> Result<&BalanceSnapshot, DomainError> {
    snapshots
        .iter()
        .find(|snapshot| snapshot.account_id() == account_id)
        .ok_or(DomainError::AccountNotFound)
}

/// Encode the receipt a later retry replays.
pub(crate) fn encode_receipt<T: Serialize>(receipt: &T) -> Result<CachedResponse, UseCaseError> {
    serde_json::to_string(receipt)
        .map(CachedResponse::new)
        .map_err(|error| {
            DomainError::Storage(format!("could not encode a receipt for replay: {error}")).into()
        })
}

/// Decode a stored receipt.
pub(crate) fn decode_receipt<T: DeserializeOwned>(
    response: &CachedResponse,
) -> Result<T, UseCaseError> {
    serde_json::from_str(response.as_str()).map_err(|error| {
        DomainError::Storage(format!("could not decode a stored receipt: {error}")).into()
    })
}

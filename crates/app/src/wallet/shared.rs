//! Pieces every money use case needs: opening a wallet on demand, finding a
//! locked snapshot, and encoding the receipt a retry replays.
//!
//! These are `pub(crate)` on purpose. They are not a public API — they are the
//! parts of the movement recipe that would otherwise be copied into each use
//! case and drift apart, which for money means two paths that disagree about
//! what "the same request" means.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use kudicall_common::{
    Currency, IdempotencyKey, LedgerAccountId, LedgerTransactionId, Money, UserId, WalletId,
};
use kudicall_domain::error::DomainError;
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::wallet::entity::{BalanceSnapshot, LedgerAccount, LedgerTransaction, Wallet};
use kudicall_domain::wallet::invariant::non_negative;
use kudicall_domain::wallet::port::{CachedResponse, LedgerRepository, WalletTx, WalletUnitOfWork};
use kudicall_domain::wallet::service::withdrawal::{
    Compensation, PayoutFailureReason, PayoutTarget, StoredDispatchedWithdrawal, Withdrawal,
};
use kudicall_domain::wallet::value_object::{
    LedgerAccountKind, LedgerTransactionKind, TransactionStatus,
};
use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::error::UseCaseError;

/// Open a wallet and its ledger account for a user who has none, inside the
/// caller's transaction.
///
/// The wallet therefore cannot exist without the movement that created it: if
/// the movement rolls back, so does the wallet.
pub(crate) async fn open_wallet_for(
    tx: &mut Box<dyn WalletTx>,
    user_id: UserId,
    currency: Currency,
) -> Result<Wallet, UseCaseError> {
    let account = LedgerAccount::user_wallet(LedgerAccountId::generate(), user_id, currency);
    let wallet = Wallet::open(WalletId::generate(), user_id, &account)?;
    tx.open_wallet(&wallet, &account).await?;
    Ok(wallet)
}

/// Load an account that must exist, inside the caller's transaction.
pub(crate) async fn load_account(
    tx: &mut Box<dyn WalletTx>,
    account_id: LedgerAccountId,
) -> Result<LedgerAccount, UseCaseError> {
    tx.find_account(account_id)
        .await?
        .ok_or(DomainError::AccountNotFound)
        .map_err(UseCaseError::from)
}

/// Pick one account's snapshot out of the set that was locked.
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
///
/// A receipt that will not decode means the shape changed under a key that is
/// still live. Improvising a replacement would tell a client their money moved
/// differently than it did, so this fails instead.
pub(crate) fn decode_receipt<T: DeserializeOwned>(
    response: &CachedResponse,
) -> Result<T, UseCaseError> {
    serde_json::from_str(response.as_str()).map_err(|error| {
        DomainError::Storage(format!("could not decode a stored receipt: {error}")).into()
    })
}

/// What [`settle_or_compensate_withdrawal`] needs to know about a withdrawal,
/// independent of the rail that carried it.
///
/// Both rails' outbox payloads reduce to this: the amount the recipient was to
/// receive, the key the request carried, and where it was going. Everything else
/// the settle logic needs it re-derives from the ledger transaction itself.
pub(crate) struct WithdrawalContext {
    /// What the recipient was to receive — net of the fee.
    pub amount: Money,
    /// The originating request's idempotency key.
    pub idempotency_key: IdempotencyKey,
    /// Where the money was going.
    pub target: PayoutTarget,
}

/// What the provider told us about a dispatched withdrawal.
///
/// Shared by `HandleMonnifyWebhook`, which learns this from a signed webhook,
/// and the outbox worker, which can learn it synchronously from the
/// provider's own dispatch acknowledgement — the same two outcomes, from two
/// different messengers.
pub(crate) enum SettleResolution {
    /// The payout arrived: post the pending debit.
    Settled { provider_reference: String },
    /// The payout did not arrive: make the debit good.
    Failed { reason: PayoutFailureReason },
}

/// What [`settle_or_compensate_withdrawal`] actually did.
pub(crate) enum SettleApplied {
    /// The pending debit posted.
    Settled,
    /// The debit was made good — archived if still pending, reversed if it
    /// had already posted.
    Compensated,
    /// The debit had already left `Pending` by the time this call reached
    /// the lock (or before it). Providers and webhooks both redeliver;
    /// nothing to do either way.
    AlreadyResolved,
}

/// Settle or compensate a dispatched withdrawal, under a row lock on its debit
/// transaction, so a second delivery racing the first cannot double-apply
/// either outcome.
///
/// # Why this is shared
///
/// `HandleMonnifyWebhook` and the outbox worker both learn a payout's outcome
/// — one from a signed webhook, one from a provider's own synchronous
/// acknowledgement — and both must apply it identically: same lock, same
/// typestate transition, same snapshot fold. Two copies of this would be two
/// chances to disagree about what "settled" means, which for money is a
/// reconciliation incident waiting to happen.
///
/// `debit` is the caller's own already-fetched read of the transaction, used
/// only for the cheap pre-lock pending check; the lock this function takes is
/// on the same row, re-read fresh.
///
/// # Errors
///
/// Propagates any [`DomainError`] from the unit of work, and
/// [`UseCaseError::WalletNotFound`] if the withdrawing user's wallet is gone.
pub(crate) async fn settle_or_compensate_withdrawal(
    unit_of_work: &Arc<dyn WalletUnitOfWork>,
    debit: &LedgerTransaction,
    context: &WithdrawalContext,
    resolution: SettleResolution,
    now: DateTime<Utc>,
    realtime: &Arc<dyn RealtimePublisher>,
) -> Result<SettleApplied, UseCaseError> {
    if debit.status() != TransactionStatus::Pending {
        return Ok(SettleApplied::AlreadyResolved);
    }

    let user_id = debit.initiated_by().ok_or_else(|| {
        DomainError::Storage(format!(
            "debit transaction {} has no initiating user",
            debit.id()
        ))
    })?;

    // The recipient's amount is the outbox payload's own record of it; the
    // fee is whatever the wallet-debit leg exceeded it by. Re-deriving both
    // from the ledger transaction itself, rather than trusting a second
    // stored copy, is what `from_stored`'s re-run invariants are for.
    let total_debit = debit.total_debits()?;
    let fee = (total_debit - context.amount).map_err(DomainError::from)?;

    let withdrawal = Withdrawal::from_stored(StoredDispatchedWithdrawal {
        user_id,
        amount: context.amount,
        fee,
        idempotency_key: context.idempotency_key,
        debit_transaction_id: debit.id(),
        destination: context.target.clone(),
    })?;

    let currency = context.amount.currency();
    let mut tx = unit_of_work.begin().await?;

    let Some((mut locked_transaction, sequences)) =
        tx.find_transaction_for_update(debit.id()).await?
    else {
        return Err(DomainError::Storage(format!(
            "debit transaction {} vanished between the initial read and the lock",
            debit.id()
        ))
        .into());
    };

    // Re-checked under lock: the non-transactional read above is a fast
    // path, not the guard. A second delivery that raced past it and got
    // here first has already moved this transaction out of Pending.
    if locked_transaction.status() != TransactionStatus::Pending {
        return Ok(SettleApplied::AlreadyResolved);
    }

    let wallet = tx
        .find_wallet(user_id, currency)
        .await?
        .ok_or(UseCaseError::WalletNotFound { user_id, currency })?;
    let wallet_account = load_account(&mut tx, wallet.account_id()).await?;
    let settlement = tx
        .find_platform_account(LedgerAccountKind::SettlementBank, currency)
        .await?
        .ok_or(DomainError::AccountNotFound)?;
    let revenue = tx
        .find_platform_account(LedgerAccountKind::PlatformRevenue, currency)
        .await?
        .ok_or(DomainError::AccountNotFound)?;
    let accounts = [&wallet_account, &settlement, &revenue];

    let (outcome, new_balance) = match resolution {
        SettleResolution::Settled { provider_reference } => {
            let settled = withdrawal.settle(&mut locked_transaction, provider_reference, now)?;
            tx.save_transaction_status(&locked_transaction).await?;
            let _ = settled; // consumed only for the typestate transition

            let snapshots =
                apply_to_snapshots(&mut tx, &locked_transaction, sequences, &accounts, now).await?;
            let balance = snapshot_for(&snapshots, wallet_account.id())?.balance();

            (SettleApplied::Settled, Some(balance))
        }
        SettleResolution::Failed { reason } => {
            let failed = withdrawal.fail(reason);
            let compensation = failed.compensate(&mut locked_transaction, now)?;
            tx.save_transaction_status(&locked_transaction).await?;

            // Only a *reversed* compensation moves money — an archived one
            // never posted in the first place (the pending debit is simply
            // discarded), so there is no balance change and nothing to
            // publish.
            let new_balance = if let Compensation::Reversed(reversal) = compensation {
                let reversal_sequences = tx.append(&reversal).await?;
                let snapshots =
                    apply_to_snapshots(&mut tx, &reversal, reversal_sequences, &accounts, now)
                        .await?;
                Some(snapshot_for(&snapshots, wallet_account.id())?.balance())
            } else {
                None
            };

            (SettleApplied::Compensated, new_balance)
        }
    };

    tx.commit().await?;

    // Best-effort, after commit — a missed event self-heals on the next
    // balance fetch. `new_balance` is `None` for an archived-only
    // compensation, where nothing actually moved.
    if let Some(new_balance) = new_balance {
        let transaction_kind = match outcome {
            SettleApplied::Settled => LedgerTransactionKind::Withdrawal,
            _ => LedgerTransactionKind::Reversal,
        };
        let description = match outcome {
            SettleApplied::Settled => format!("Withdrawal of {} settled", context.amount),
            _ => format!("Withdrawal of {} reversed", context.amount),
        };
        if let Err(e) = realtime
            .publish(
                user_id,
                RealtimeEvent::BalanceUpdated {
                    new_balance,
                    transaction_kind: transaction_kind.as_str().to_string(),
                    amount: context.amount,
                    transaction_id: debit.id(),
                },
            )
            .await
        {
            tracing::warn!("failed to publish BalanceUpdated event: {e}");
        }
        if let Err(e) = realtime
            .publish(
                user_id,
                RealtimeEvent::TransactionNotification {
                    transaction_kind: transaction_kind.as_str().to_string(),
                    amount: context.amount,
                    description,
                    transaction_id: debit.id(),
                },
            )
            .await
        {
            tracing::warn!("failed to publish TransactionNotification event: {e}");
        }
    }

    Ok(outcome)
}

/// Fold a transaction's entries into the snapshots of the accounts it names,
/// locking them first.
///
/// Shared between the settle path (the original debit transaction, now
/// posting) and the failed-after-settlement path (a fresh reversal
/// transaction) — both need the identical apply-and-save loop
/// [`TransferFunds`](crate::wallet::transfer_funds::TransferFunds) established
/// for advancing snapshots after `append`.
pub(crate) async fn apply_to_snapshots(
    tx: &mut Box<dyn WalletTx>,
    transaction: &LedgerTransaction,
    sequences: Vec<u64>,
    accounts: &[&LedgerAccount; 3],
    now: DateTime<Utc>,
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

/// Look a debit transaction up by its own id, for a caller that already knows
/// it — the outbox worker's entry point, as opposed to `HandleMonnifyWebhook`,
/// which must first resolve one from an idempotency key it was only handed as
/// a webhook reference.
pub(crate) async fn find_debit_transaction(
    ledger: &Arc<dyn LedgerRepository>,
    debit_transaction_id: LedgerTransactionId,
) -> Result<LedgerTransaction, UseCaseError> {
    ledger.find(debit_transaction_id).await?.ok_or_else(|| {
        DomainError::Storage(format!(
            "no ledger transaction {debit_transaction_id} for a claimed outbox payout"
        ))
        .into()
    })
}

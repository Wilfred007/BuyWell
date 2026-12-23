//! `DispatchStellarPayouts`: claim due Stellar payout messages and send them.
//!
//! The Stellar counterpart of
//! [`DispatchOutboxPayouts`](crate::wallet::dispatch_outbox_payouts::DispatchOutboxPayouts),
//! and deliberately a separate worker rather than a branch inside it: the bank
//! path settles from a provider webhook and can leave a payout merely *accepted*;
//! Stellar has no webhook and either settles, provably fails, or is still in
//! flight. Folding the two together would put both state machines behind one set
//! of conditionals, in the code that decides when money is refunded.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use kudicall_common::Clock;
use kudicall_domain::error::DomainError;
use kudicall_domain::realtime::RealtimePublisher;
use kudicall_domain::wallet::port::{
    ClaimedOutboxMessage, LedgerRepository, Outbox, OutboxMessageKind, StellarPayoutRejection,
    StellarPayoutResult, StellarPayoutSender, WalletUnitOfWork,
};
use kudicall_domain::wallet::service::withdrawal::PayoutFailureReason;

use crate::error::UseCaseError;
use crate::wallet::outbox_backoff::{BackoffDecision, OutboxBackoff};
use crate::wallet::shared::{
    find_debit_transaction, settle_or_compensate_withdrawal, SettleApplied, SettleResolution,
};
use crate::wallet::withdraw_funds::StellarPayoutPayload;

/// What happened to one claimed message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StellarDispatchOutcome {
    /// The payment is on-chain: the pending debit posted.
    Settled,
    /// The payment is **proven not to have happened**: the debit was made good.
    Compensated,
    /// The withdrawal had already left `Pending` by the time this reached the lock.
    AlreadyResolved,
    /// Submitted, outcome not yet known. Rescheduled; **not** refunded.
    StillPending,
    /// The sender could not be reached or could not tell. Rescheduled; **not**
    /// refunded.
    Retried,
    /// No further attempt will be made. Either the message was malformed, or its
    /// attempts ran out **with the payment's outcome still unknown** — which needs a
    /// person, because the money may or may not have moved.
    Dead,
}

/// Tally of one claim-and-send pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StellarDispatchReport {
    /// How many due messages were claimed.
    pub claimed: usize,
    /// Payments confirmed on-chain.
    pub settled: usize,
    /// Debits made good after a proven failure.
    pub compensated: usize,
    /// Found already resolved.
    pub already_resolved: usize,
    /// Still in flight, rescheduled.
    pub still_pending: usize,
    /// Rescheduled after a transport or lookup failure.
    pub retried: usize,
    /// Abandoned.
    pub dead: usize,
}

impl StellarDispatchReport {
    fn record(&mut self, outcome: StellarDispatchOutcome) {
        self.claimed += 1;
        match outcome {
            StellarDispatchOutcome::Settled => self.settled += 1,
            StellarDispatchOutcome::Compensated => self.compensated += 1,
            StellarDispatchOutcome::AlreadyResolved => self.already_resolved += 1,
            StellarDispatchOutcome::StillPending => self.still_pending += 1,
            StellarDispatchOutcome::Retried => self.retried += 1,
            StellarDispatchOutcome::Dead => self.dead += 1,
        }
    }
}

/// Claim due Stellar payout messages and send each one.
///
/// # Transaction boundary
///
/// The send happens with no transaction open. The debit it settles or compensates
/// was committed by `WithdrawFunds` in a transaction of its own; settling or
/// compensating opens a **new** one, held only for the lock-check-write-commit
/// sequence in [`settle_or_compensate_withdrawal`]. A network call is never made
/// while a row lock is held.
///
/// # When money is refunded — the whole point of this type
///
/// **Only** on [`StellarPayoutResult::Rejected`], which the sender promises means
/// *proven not to have happened*. Everything else leaves the debit pending:
///
/// - `Pending`: it may yet apply. Ask again later.
/// - an error: the outcome is unknown. Ask again later.
/// - attempts exhausted while still unsure: the message goes **dead and the debit
///   stays pending**. A person looks up the transaction on-chain and decides. The
///   opposite default — refund when in doubt — pays the user twice whenever a
///   submitted transaction lands after we gave up on it.
pub struct DispatchStellarPayouts {
    outbox: Arc<dyn Outbox>,
    sender: Arc<dyn StellarPayoutSender>,
    ledger: Arc<dyn LedgerRepository>,
    unit_of_work: Arc<dyn WalletUnitOfWork>,
    backoff: OutboxBackoff,
    clock: Arc<dyn Clock>,
    realtime: Arc<dyn RealtimePublisher>,
}

impl DispatchStellarPayouts {
    /// Build the use case.
    pub fn new(
        outbox: Arc<dyn Outbox>,
        sender: Arc<dyn StellarPayoutSender>,
        ledger: Arc<dyn LedgerRepository>,
        unit_of_work: Arc<dyn WalletUnitOfWork>,
        backoff: OutboxBackoff,
        clock: Arc<dyn Clock>,
        realtime: Arc<dyn RealtimePublisher>,
    ) -> Self {
        Self {
            outbox,
            sender,
            ledger,
            unit_of_work,
            backoff,
            clock,
            realtime,
        }
    }

    /// Claim up to `limit` due messages and send each in turn.
    ///
    /// One message's failure does not abort the batch; it is logged and the rest
    /// still get their attempt. Messages are handled **one at a time**, never
    /// concurrently: payments from one account serialise on its sequence number, and
    /// two in flight at once would race for it.
    ///
    /// # Errors
    ///
    /// Only if the claim itself fails.
    pub async fn run_once(&self, limit: u32) -> Result<StellarDispatchReport, UseCaseError> {
        let now = self.clock.now();
        let claimed = self
            .outbox
            .claim_kind(OutboxMessageKind::StellarPayout, limit, now)
            .await?;

        let mut report = StellarDispatchReport::default();
        for message in claimed {
            match self.dispatch_one(&message, now).await {
                Ok(outcome) => report.record(outcome),
                Err(error) => {
                    report.claimed += 1;
                    tracing::error!(
                        outbox_message_id = %message.id(),
                        %error,
                        "stellar payout worker could not handle a claimed message"
                    );
                }
            }
        }
        Ok(report)
    }

    async fn dispatch_one(
        &self,
        message: &ClaimedOutboxMessage,
        now: DateTime<Utc>,
    ) -> Result<StellarDispatchOutcome, UseCaseError> {
        let decoded = serde_json::from_str::<StellarPayoutPayload>(message.payload())
            .map_err(|error| {
                DomainError::Storage(format!(
                    "could not decode a stellar payout payload: {error}"
                ))
            })
            .and_then(|payload| {
                let instruction = payload.instruction()?;
                Ok((payload, instruction))
            });
        let (payload, instruction) = match decoded {
            Ok(pair) => pair,
            Err(error) => {
                // Malformed beyond what any retry could fix. Abandoned without a
                // refund: we cannot even say what it was meant to pay.
                self.outbox.mark_dead(message.id(), now).await?;
                tracing::error!(
                    outbox_message_id = %message.id(),
                    %error,
                    "a stellar payout message could not be decoded and was abandoned; \
                     its debit is still pending and needs a person"
                );
                return Ok(StellarDispatchOutcome::Dead);
            }
        };

        match self.sender.send(&instruction).await {
            Ok(StellarPayoutResult::Settled { tx_hash }) => {
                self.outbox.mark_dispatched(message.id(), now).await?;
                self.apply(
                    &payload,
                    SettleResolution::Settled {
                        provider_reference: tx_hash.to_string(),
                    },
                    now,
                )
                .await
            }
            Ok(StellarPayoutResult::Rejected(rejection)) => {
                self.outbox.mark_dispatched(message.id(), now).await?;
                if rejection == StellarPayoutRejection::PlatformUnderfunded {
                    // The user is refunded, but this is ours to fix before the next
                    // withdrawal fails the same way.
                    tracing::error!(
                        outbox_message_id = %message.id(),
                        "the platform account could not fund a stellar payout"
                    );
                }
                self.apply(
                    &payload,
                    SettleResolution::Failed {
                        reason: failure_reason(&rejection),
                    },
                    now,
                )
                .await
            }
            Ok(StellarPayoutResult::Pending { .. }) => {
                self.reschedule(message, now, true, "still pending").await
            }
            Err(error) => {
                tracing::warn!(
                    outbox_message_id = %message.id(),
                    %error,
                    "stellar payout send failed with an unknown outcome"
                );
                self.reschedule(message, now, false, "send failed").await
            }
        }
    }

    /// Push the message back, or give up on it — **without** touching the ledger.
    async fn reschedule(
        &self,
        message: &ClaimedOutboxMessage,
        now: DateTime<Utc>,
        known_pending: bool,
        why: &str,
    ) -> Result<StellarDispatchOutcome, UseCaseError> {
        let attempts = message.attempts() + 1;
        match self.backoff.decide(attempts, now) {
            BackoffDecision::RetryAt(at) => {
                self.outbox.mark_failed(message.id(), at).await?;
                Ok(if known_pending {
                    StellarDispatchOutcome::StillPending
                } else {
                    StellarDispatchOutcome::Retried
                })
            }
            BackoffDecision::Dead => {
                self.outbox.mark_dead(message.id(), now).await?;
                tracing::error!(
                    outbox_message_id = %message.id(),
                    reason = why,
                    "a stellar payout ran out of attempts with its outcome UNKNOWN. \
                     The debit is still pending and has NOT been refunded: the payment \
                     may have landed. Look the transaction up on-chain before resolving."
                );
                Ok(StellarDispatchOutcome::Dead)
            }
        }
    }

    async fn apply(
        &self,
        payload: &StellarPayoutPayload,
        resolution: SettleResolution,
        now: DateTime<Utc>,
    ) -> Result<StellarDispatchOutcome, UseCaseError> {
        let debit = find_debit_transaction(&self.ledger, payload.debit_transaction_id).await?;
        let applied = settle_or_compensate_withdrawal(
            &self.unit_of_work,
            &debit,
            &payload.context()?,
            resolution,
            now,
            &self.realtime,
        )
        .await?;
        Ok(match applied {
            SettleApplied::Settled => StellarDispatchOutcome::Settled,
            SettleApplied::Compensated => StellarDispatchOutcome::Compensated,
            SettleApplied::AlreadyResolved => StellarDispatchOutcome::AlreadyResolved,
        })
    }
}

/// How a proven rejection is recorded against the withdrawal.
fn failure_reason(rejection: &StellarPayoutRejection) -> PayoutFailureReason {
    match rejection {
        StellarPayoutRejection::DestinationCannotReceive => PayoutFailureReason::InvalidAccount,
        StellarPayoutRejection::PlatformUnderfunded => PayoutFailureReason::ProviderError,
        StellarPayoutRejection::Failed(_) => PayoutFailureReason::Rejected,
    }
}

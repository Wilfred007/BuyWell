//! `DispatchOutboxPayouts` (P7-12): claim due payout messages and hand them to
//! the payout provider.
//!
//! `WithdrawFunds` debits a wallet and writes a payout instruction to the
//! outbox, inside its own transaction; this use case is the worker that
//! drains that queue afterwards. It is the piece that makes a withdrawal real
//! — without it, `WithdrawFunds` writes a pending debit and an outbox row
//! that nothing ever picks up.

use std::sync::Arc;

use chrono::{DateTime, Utc};
use kudicall_common::Clock;
use kudicall_domain::error::DomainError;
use kudicall_domain::realtime::RealtimePublisher;
use kudicall_domain::wallet::port::{
    ClaimedOutboxMessage, LedgerRepository, Outbox, PayoutProvider, PayoutStatus, WalletUnitOfWork,
};
use kudicall_domain::wallet::service::withdrawal::{
    PayoutDestination, PayoutFailureReason, PayoutInstruction,
};

use crate::error::UseCaseError;
use crate::wallet::outbox_backoff::{BackoffDecision, OutboxBackoff};
use crate::wallet::shared::{
    find_debit_transaction, settle_or_compensate_withdrawal, SettleApplied, SettleResolution,
};
use crate::wallet::withdraw_funds::PayoutPayload;

/// What happened to one claimed message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DispatchOutcome {
    /// The provider accepted the instruction; the ledger stays pending,
    /// awaiting a webhook.
    Accepted,
    /// The provider confirmed delivery synchronously: the pending debit
    /// posted.
    Settled,
    /// The provider refused synchronously: the debit was made good.
    Compensated,
    /// The withdrawal had already left `Pending` by the time this delivery
    /// reached the lock — a redelivery racing an earlier resolution.
    AlreadyResolved,
    /// A transport failure; rescheduled per the backoff policy.
    Retried,
    /// Attempts are exhausted, or the message could never be delivered (a
    /// malformed payload). No further attempt will be made.
    Dead,
}

/// Tally of one claim-and-dispatch pass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DispatchReport {
    /// How many due messages were claimed this pass.
    pub claimed: usize,
    /// The provider accepted; the ledger is untouched, awaiting a webhook.
    pub accepted: usize,
    /// The provider confirmed synchronously: a debit posted.
    pub settled: usize,
    /// The provider refused synchronously: a debit was made good.
    pub compensated: usize,
    /// A redelivery found the withdrawal already resolved.
    pub already_resolved: usize,
    /// A transport failure rescheduled the message.
    pub retried: usize,
    /// A message will never be attempted again.
    pub dead: usize,
}

impl DispatchReport {
    fn record(&mut self, outcome: DispatchOutcome) {
        self.claimed += 1;
        match outcome {
            DispatchOutcome::Accepted => self.accepted += 1,
            DispatchOutcome::Settled => self.settled += 1,
            DispatchOutcome::Compensated => self.compensated += 1,
            DispatchOutcome::AlreadyResolved => self.already_resolved += 1,
            DispatchOutcome::Retried => self.retried += 1,
            DispatchOutcome::Dead => self.dead += 1,
        }
    }
}

/// Claim due payout messages from the outbox and hand them to the payout
/// provider.
///
/// # Transaction boundary
///
/// The provider call happens with no open transaction — the
/// debit it settles or compensates was already committed by `WithdrawFunds`,
/// in a transaction of its own. Settling or compensating afterwards opens a
/// *new* transaction, held only for the lock-check-write-commit sequence
/// [`settle_or_compensate_withdrawal`] runs, never across the provider call
/// itself.
///
/// # Delivery vs. outcome are separate questions
///
/// Whether the outbox message is marked delivered depends only on whether the
/// provider *answered* — accepted, settled, and rejected are all a definite
/// answer, so all three stop retrying delivery. What the ledger does with
/// that answer is a second, independent decision. Only a transport failure —
/// the provider did not answer at all — reschedules delivery.
pub struct DispatchOutboxPayouts {
    outbox: Arc<dyn Outbox>,
    provider: Arc<dyn PayoutProvider>,
    ledger: Arc<dyn LedgerRepository>,
    unit_of_work: Arc<dyn WalletUnitOfWork>,
    backoff: OutboxBackoff,
    clock: Arc<dyn Clock>,
    realtime: Arc<dyn RealtimePublisher>,
}

impl DispatchOutboxPayouts {
    /// Build the use case.
    pub fn new(
        outbox: Arc<dyn Outbox>,
        provider: Arc<dyn PayoutProvider>,
        ledger: Arc<dyn LedgerRepository>,
        unit_of_work: Arc<dyn WalletUnitOfWork>,
        backoff: OutboxBackoff,
        clock: Arc<dyn Clock>,
        realtime: Arc<dyn RealtimePublisher>,
    ) -> Self {
        Self {
            outbox,
            provider,
            ledger,
            unit_of_work,
            backoff,
            clock,
            realtime,
        }
    }

    /// Claim up to `limit` due messages and dispatch each in turn.
    ///
    /// One message's failure does not abort the batch: every other due
    /// message still gets its own attempt this pass. A message-level error is
    /// logged at `error!` rather than returned, since an outbox message this
    /// use case could not even classify is worth a human's attention but must
    /// not stop the rest of the queue draining.
    ///
    /// # Errors
    ///
    /// Only if the claim itself fails — a single message's own failure is
    /// handled and logged, not propagated.
    pub async fn run_once(&self, limit: u32) -> Result<DispatchReport, UseCaseError> {
        let now = self.clock.now();
        let claimed = self
            .outbox
            .claim_kind(
                kudicall_domain::wallet::port::OutboxMessageKind::Payout,
                limit,
                now,
            )
            .await?;

        let mut report = DispatchReport::default();
        for message in claimed {
            match self.dispatch_one(&message, now).await {
                Ok(outcome) => report.record(outcome),
                Err(error) => {
                    report.claimed += 1;
                    tracing::error!(
                        outbox_message_id = %message.id(),
                        %error,
                        "outbox worker could not dispatch a claimed payout"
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
    ) -> Result<DispatchOutcome, UseCaseError> {
        let decoded = self.decode(message);
        let (payload, instruction) = match decoded {
            Ok(pair) => pair,
            Err(error) => {
                // Malformed beyond what any retry could fix: abandon it now
                // rather than spend the whole backoff schedule confirming
                // what is already certain. Handled, not propagated — `Dead`
                // is this message's real, final outcome, not a batch-level
                // fault.
                self.outbox.mark_dead(message.id(), now).await?;
                tracing::error!(
                    outbox_message_id = %message.id(),
                    %error,
                    "a payout message could not be decoded and was abandoned"
                );
                return Ok(DispatchOutcome::Dead);
            }
        };

        match self.provider.dispatch(&instruction).await {
            Ok(ack) => {
                self.outbox.mark_dispatched(message.id(), now).await?;
                match ack.status() {
                    PayoutStatus::Accepted => Ok(DispatchOutcome::Accepted),
                    PayoutStatus::Settled | PayoutStatus::Rejected => {
                        let debit =
                            find_debit_transaction(&self.ledger, payload.debit_transaction_id)
                                .await?;
                        let resolution = match ack.status() {
                            PayoutStatus::Settled => SettleResolution::Settled {
                                provider_reference: ack.reference().to_string(),
                            },
                            PayoutStatus::Rejected => SettleResolution::Failed {
                                reason: PayoutFailureReason::Rejected,
                            },
                            PayoutStatus::Accepted => unreachable!("handled above"),
                        };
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
                            SettleApplied::Settled => DispatchOutcome::Settled,
                            SettleApplied::Compensated => DispatchOutcome::Compensated,
                            SettleApplied::AlreadyResolved => DispatchOutcome::AlreadyResolved,
                        })
                    }
                }
            }
            Err(error) => {
                let attempts = message.attempts() + 1;
                match self.backoff.decide(attempts, now) {
                    BackoffDecision::RetryAt(at) => {
                        self.outbox.mark_failed(message.id(), at).await?;
                        Ok(DispatchOutcome::Retried)
                    }
                    BackoffDecision::Dead => {
                        self.outbox.mark_dead(message.id(), now).await?;
                        tracing::error!(
                            outbox_message_id = %message.id(),
                            %error,
                            "a payout exhausted its delivery attempts"
                        );
                        Ok(DispatchOutcome::Dead)
                    }
                }
            }
        }
    }

    /// Decode a claimed message's payload into the instruction the provider
    /// needs.
    fn decode(
        &self,
        message: &ClaimedOutboxMessage,
    ) -> Result<(PayoutPayload, PayoutInstruction), UseCaseError> {
        let payload: PayoutPayload = serde_json::from_str(message.payload()).map_err(|error| {
            DomainError::Storage(format!("could not decode a payout payload: {error}"))
        })?;
        let destination = PayoutDestination::new(&payload.bank_code, &payload.account_number)?;
        let instruction = PayoutInstruction::from_stored(
            payload.idempotency_key,
            payload.amount,
            destination,
            payload.debit_transaction_id,
        );
        Ok((payload, instruction))
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;
    use std::sync::Arc;

    use chrono::{DateTime, Duration, Utc};
    use kudicall_common::{
        Currency, IdempotencyKey, LedgerAccountId, LedgerTransactionId, Money, OutboxMessageId,
        TestClock, UserId,
    };
    use kudicall_domain::error::DomainError;
    use kudicall_domain::wallet::entity::{LedgerAccount, Wallet};
    use kudicall_domain::wallet::port::{OutboxMessageKind, PayoutAcknowledgement, PayoutStatus};
    use kudicall_domain::wallet::service::withdrawal::{
        PayoutDestination, Withdrawal as DomainWithdrawal,
    };
    use kudicall_domain::wallet::value_object::{LedgerAccountKind, TransactionStatus};
    use rust_decimal::dec;

    use crate::wallet::outbox_backoff::OutboxBackoff;
    use crate::wallet::testing::{
        FakeLedgerRepository, FakePayoutProvider, FakeWalletUnitOfWork, FakeWorkerOutbox,
        SharedStore, Store,
    };
    use crate::wallet::withdraw_funds::PayoutPayload;

    use super::*;

    fn now() -> DateTime<Utc> {
        DateTime::from_timestamp(1_786_000_000, 0).expect("a valid instant")
    }

    fn naira(amount: rust_decimal::Decimal) -> Money {
        Money::new(amount, Currency::Ngn).expect("within the scale bound")
    }

    struct Fixture {
        store: SharedStore,
        outbox: FakeWorkerOutbox,
        clock: Arc<TestClock>,
        wallet_account: LedgerAccountId,
        debit_transaction_id: LedgerTransactionId,
        message_id: OutboxMessageId,
    }

    /// A store holding one pending debit and its outbox message, exactly as
    /// `WithdrawFunds` would have left them.
    fn fixture(opening: rust_decimal::Decimal) -> Fixture {
        let mut store = Store::default();
        let user_id = UserId::generate();

        let account =
            LedgerAccount::user_wallet(LedgerAccountId::generate(), user_id, Currency::Ngn);
        let wallet_account = account.id();
        let wallet =
            Wallet::open(kudicall_common::WalletId::generate(), user_id, &account).expect("opens");
        store.with_wallet(wallet, account.clone(), naira(opening));

        let settlement = LedgerAccount::platform(
            LedgerAccountId::generate(),
            LedgerAccountKind::SettlementBank,
            Currency::Ngn,
        )
        .expect("a platform account");
        let revenue = LedgerAccount::platform(
            LedgerAccountId::generate(),
            LedgerAccountKind::PlatformRevenue,
            Currency::Ngn,
        )
        .expect("a platform account");
        store.with_platform_account(settlement.clone(), Money::zero(Currency::Ngn));
        store.with_platform_account(revenue.clone(), Money::zero(Currency::Ngn));

        let key = IdempotencyKey::generate();
        let (withdrawal, transaction) =
            DomainWithdrawal::request(user_id, naira(dec!(1000.00)), naira(dec!(10.00)), key)
                .expect("a valid withdrawal")
                .debit(
                    &account,
                    &settlement,
                    &revenue,
                    LedgerTransactionId::generate(),
                    now(),
                )
                .expect("debits");
        let debit_transaction_id = transaction.id();

        let mut seqs = Vec::new();
        for _ in transaction.entries() {
            store.next_seq += 1;
            seqs.push(store.next_seq);
        }
        store.entry_sequences.insert(debit_transaction_id, seqs);
        store.transactions.push(transaction);

        let (_dispatched, instruction) = withdrawal
            .enqueue(PayoutDestination::new("058", "0123456789").expect("a valid destination"));
        let payload = PayoutPayload {
            idempotency_key: instruction.idempotency_key(),
            amount: instruction.amount(),
            bank_code: instruction.destination().bank_code().to_string(),
            account_number: instruction.destination().account_number().to_string(),
            debit_transaction_id: instruction.debit_transaction_id(),
        };

        let outbox = FakeWorkerOutbox::new();
        let message_id = OutboxMessageId::generate();
        outbox.seed(
            message_id,
            OutboxMessageKind::Payout,
            serde_json::to_string(&payload).expect("serialises"),
            now(),
        );

        Fixture {
            store: Arc::new(std::sync::Mutex::new(store)),
            outbox,
            clock: Arc::new(TestClock::new(now())),
            wallet_account,
            debit_transaction_id,
            message_id,
        }
    }

    fn status_of(fixture: &Fixture) -> TransactionStatus {
        fixture
            .store
            .lock()
            .expect("not poisoned")
            .transactions
            .iter()
            .find(|transaction| transaction.id() == fixture.debit_transaction_id)
            .expect("the debit transaction exists")
            .status()
    }

    fn balance_of(fixture: &Fixture, account_id: LedgerAccountId) -> Money {
        fixture
            .store
            .lock()
            .expect("not poisoned")
            .balance(account_id)
            .expect("a snapshot")
    }

    /// A backoff with a short, deterministic schedule so tests do not need
    /// real wall-clock waits: base 2s, cap 60s, 2 attempts before dead.
    fn backoff() -> OutboxBackoff {
        OutboxBackoff::new(
            NonZeroU32::new(2).expect("non-zero"),
            NonZeroU32::new(60).expect("non-zero"),
            NonZeroU32::new(2).expect("non-zero"),
        )
    }

    fn use_case(fixture: &Fixture, provider: Arc<FakePayoutProvider>) -> DispatchOutboxPayouts {
        DispatchOutboxPayouts::new(
            Arc::new(fixture.outbox.clone()),
            provider,
            Arc::new(FakeLedgerRepository::new(Arc::clone(&fixture.store))),
            Arc::new(FakeWalletUnitOfWork::new(Arc::clone(&fixture.store))),
            backoff(),
            Arc::clone(&fixture.clock) as Arc<dyn kudicall_common::Clock>,
            Arc::new(crate::wallet::testing::FakeRealtimePublisher::default()),
        )
    }

    #[tokio::test]
    async fn an_accepted_payout_is_marked_dispatched_and_leaves_the_ledger_pending() {
        let fixture = fixture(dec!(10_000));
        let provider = Arc::new(FakePayoutProvider::returning(PayoutAcknowledgement::new(
            "MNFY|1",
            PayoutStatus::Accepted,
        )));
        let uc = use_case(&fixture, provider);

        let report = uc.run_once(10).await.expect("runs");

        assert_eq!(report.claimed, 1);
        assert_eq!(report.accepted, 1);
        assert!(fixture.outbox.is_dispatched(fixture.message_id));
        assert_eq!(status_of(&fixture), TransactionStatus::Pending);
    }

    #[tokio::test]
    async fn a_synchronously_settled_payout_posts_the_pending_debit() {
        let fixture = fixture(dec!(10_000));
        let provider = Arc::new(FakePayoutProvider::returning(PayoutAcknowledgement::new(
            "MNFY|1",
            PayoutStatus::Settled,
        )));
        let uc = use_case(&fixture, provider);

        let report = uc.run_once(10).await.expect("runs");

        assert_eq!(report.settled, 1);
        assert!(fixture.outbox.is_dispatched(fixture.message_id));
        assert_eq!(status_of(&fixture), TransactionStatus::Posted);
        // 1010 total debited (1000 + 10 fee) from the wallet's 10,000 opening.
        assert_eq!(
            balance_of(&fixture, fixture.wallet_account),
            naira(dec!(8990.00))
        );
    }

    #[tokio::test]
    async fn a_synchronous_settlement_publishes_balance_updated() {
        let fixture = fixture(dec!(10_000));
        let realtime = Arc::new(crate::wallet::testing::FakeRealtimePublisher::default());
        let provider = Arc::new(FakePayoutProvider::returning(PayoutAcknowledgement::new(
            "MNFY|1",
            PayoutStatus::Settled,
        )));
        let uc = DispatchOutboxPayouts::new(
            Arc::new(fixture.outbox.clone()),
            provider,
            Arc::new(FakeLedgerRepository::new(Arc::clone(&fixture.store))),
            Arc::new(FakeWalletUnitOfWork::new(Arc::clone(&fixture.store))),
            backoff(),
            Arc::clone(&fixture.clock) as Arc<dyn kudicall_common::Clock>,
            realtime.clone(),
        );

        let report = uc.run_once(10).await.expect("runs");

        assert_eq!(report.settled, 1);
        assert!(
            !realtime.published.lock().unwrap().is_empty(),
            "a synchronous settle must publish the same as a webhook-driven one"
        );
    }

    #[tokio::test]
    async fn a_synchronously_rejected_payout_is_compensated() {
        let fixture = fixture(dec!(10_000));
        let provider = Arc::new(FakePayoutProvider::returning(PayoutAcknowledgement::new(
            "MNFY|1",
            PayoutStatus::Rejected,
        )));
        let uc = use_case(&fixture, provider);

        let report = uc.run_once(10).await.expect("runs");

        assert_eq!(report.compensated, 1);
        assert!(fixture.outbox.is_dispatched(fixture.message_id));
        // The debit was still pending, so it is archived, not reversed — the
        // money never left, so the balance never moved.
        assert_eq!(status_of(&fixture), TransactionStatus::Archived);
        assert_eq!(
            balance_of(&fixture, fixture.wallet_account),
            naira(dec!(10_000))
        );
    }

    #[tokio::test]
    async fn a_transport_error_reschedules_the_message_via_the_backoff_policy() {
        let fixture = fixture(dec!(10_000));
        let provider = Arc::new(FakePayoutProvider::erroring(DomainError::Storage(
            "transport timeout".to_string(),
        )));
        let uc = use_case(&fixture, provider);

        let report = uc.run_once(10).await.expect("runs");

        assert_eq!(report.retried, 1);
        assert!(!fixture.outbox.is_dispatched(fixture.message_id));
        assert!(!fixture.outbox.is_dead(fixture.message_id));
        assert_eq!(fixture.outbox.attempts(fixture.message_id), 1);
        assert_eq!(
            fixture.outbox.next_attempt_at(fixture.message_id),
            Some(now() + Duration::seconds(2))
        );
        // Nothing touched the ledger: a transport failure is not a provider
        // answer.
        assert_eq!(status_of(&fixture), TransactionStatus::Pending);
    }

    #[tokio::test]
    async fn attempts_exhausted_marks_the_message_dead() {
        let fixture = fixture(dec!(10_000));
        let provider = Arc::new(FakePayoutProvider::erroring(DomainError::Storage(
            "still down".to_string(),
        )));
        let uc = use_case(&fixture, provider);

        // First failure: attempts 0 -> 1, backoff's max_attempts is 2, so this
        // reschedules rather than kills the message.
        let first = uc.run_once(10).await.expect("first attempt runs");
        assert_eq!(first.retried, 1);

        // Advance past the rescheduled `next_attempt_at` so the second pass
        // actually claims it again.
        fixture.clock.advance(Duration::seconds(3));

        let second = uc.run_once(10).await.expect("second attempt runs");

        assert_eq!(second.dead, 1);
        assert!(fixture.outbox.is_dead(fixture.message_id));
        assert_eq!(fixture.outbox.attempts(fixture.message_id), 2);
    }

    #[tokio::test]
    async fn a_malformed_payload_is_marked_dead_without_calling_the_provider() {
        let fixture = fixture(dec!(10_000));
        // Overwrite the seeded message with a payload that will never decode.
        fixture.outbox.seed(
            fixture.message_id,
            OutboxMessageKind::Payout,
            "not json",
            now(),
        );
        let provider = Arc::new(FakePayoutProvider::returning(PayoutAcknowledgement::new(
            "MNFY|1",
            PayoutStatus::Accepted,
        )));
        let uc = use_case(&fixture, Arc::clone(&provider));

        let report = uc.run_once(10).await.expect("runs");

        assert_eq!(report.dead, 1);
        assert!(fixture.outbox.is_dead(fixture.message_id));
        assert!(provider.calls.lock().expect("not poisoned").is_empty());
    }

    #[tokio::test]
    async fn payout_worker_never_claims_chat_transfer_rows() {
        let fixture = fixture(dec!(10_000));
        let chat_message_id = OutboxMessageId::generate();
        fixture.outbox.seed(
            chat_message_id,
            OutboxMessageKind::ChatTransferMessage,
            r#"{"conversation_id":"not-a-payout"}"#,
            now() - Duration::hours(1),
        );
        let provider = Arc::new(FakePayoutProvider::returning(PayoutAcknowledgement::new(
            "MNFY|1",
            PayoutStatus::Accepted,
        )));
        let uc = use_case(&fixture, Arc::clone(&provider));

        let report = uc.run_once(10).await.expect("runs");

        assert_eq!(report.claimed, 1);
        assert_eq!(provider.calls.lock().expect("not poisoned").len(), 1);
        assert!(fixture.outbox.is_dispatched(fixture.message_id));
        assert!(!fixture.outbox.is_dispatched(chat_message_id));
        assert_eq!(fixture.outbox.attempts(chat_message_id), 0);
    }
}

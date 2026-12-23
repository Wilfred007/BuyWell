//! `HandleMonnifyWebhook` (P7-11): turn a signed disbursement event into a
//! settled or compensated withdrawal.
//!
//! # Why this exists, and what it does not do yet
//!
//! `WithdrawFunds` (P7-08) debits a wallet and queues a payout instruction; the
//! instruction is only ever *dispatched* by the outbox worker (P7-12, not yet
//! built). This use case is the other end: whenever Monnify actually reports an
//! outcome — by whatever means the instruction reached it — it settles the
//! pending debit on success or gives the money back on failure. It does not
//! depend on the worker existing; it depends only on a `PayoutInstruction`
//! having been enqueued, which `WithdrawFunds` already does.

use std::sync::Arc;

use kudicall_common::{Clock, IdempotencyKey};
use kudicall_domain::error::DomainError;
use kudicall_domain::realtime::RealtimePublisher;
use kudicall_domain::wallet::port::{
    LedgerRepository, Outbox, PaymentProvider, PayoutEvent, PayoutEventKind, PayoutWebhookGateway,
    WalletUnitOfWork, WebhookClaim, WebhookEventStore,
};
use kudicall_domain::wallet::service::withdrawal::PayoutFailureReason;
use kudicall_domain::wallet::value_object::TransactionStatus;

use crate::error::UseCaseError;
use crate::wallet::shared::{settle_or_compensate_withdrawal, SettleApplied, SettleResolution};
use crate::wallet::withdraw_funds::PayoutPayload;

/// What the handler did with an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WebhookOutcome {
    /// The withdrawal settled: the pending debit posted.
    Settled,
    /// The withdrawal failed at the provider and was made good — archived if
    /// the debit was still pending, reversed if it had already posted.
    Compensated,
    /// The event had already been seen, or the withdrawal it names had
    /// already left the `Pending` state by the time this delivery reached the
    /// lock. Providers redeliver; nothing to do either way.
    Duplicate,
    /// A verified event we have no interest in. Recorded, not acted on.
    Ignored,
}

/// Handle Monnify disbursement webhooks.
pub struct HandleMonnifyWebhook {
    gateway: Arc<dyn PayoutWebhookGateway>,
    events: Arc<dyn WebhookEventStore>,
    ledger: Arc<dyn LedgerRepository>,
    outbox: Arc<dyn Outbox>,
    unit_of_work: Arc<dyn WalletUnitOfWork>,
    clock: Arc<dyn Clock>,
    realtime: Arc<dyn RealtimePublisher>,
}

impl HandleMonnifyWebhook {
    /// Build the use case.
    pub fn new(
        gateway: Arc<dyn PayoutWebhookGateway>,
        events: Arc<dyn WebhookEventStore>,
        ledger: Arc<dyn LedgerRepository>,
        outbox: Arc<dyn Outbox>,
        unit_of_work: Arc<dyn WalletUnitOfWork>,
        clock: Arc<dyn Clock>,
        realtime: Arc<dyn RealtimePublisher>,
    ) -> Self {
        Self {
            gateway,
            events,
            ledger,
            outbox,
            unit_of_work,
            clock,
            realtime,
        }
    }

    /// Verify, claim, and act on one webhook delivery.
    ///
    /// # Order of operations, and why
    ///
    /// 1. **Verify the signature** over the raw bytes. Nothing else looks at
    ///    the body first — an unverified body is a string a stranger sent.
    /// 2. **Claim the event** in `webhook_events`. A redelivery loses the
    ///    `ON CONFLICT DO NOTHING` race and stops here.
    /// 3. **Resolve the withdrawal** by reference — our own idempotency key,
    ///    echoed back by Monnify on every attempt — and recover its payout
    ///    destination from the outbox message `WithdrawFunds` enqueued.
    /// 4. **Settle or compensate**, under a row lock on the debit transaction,
    ///    so a second delivery racing the first cannot double-apply either
    ///    outcome.
    ///
    /// # Errors
    ///
    /// - [`DomainError::InvalidWebhookSignature`] — not from Monnify, or
    ///   altered in flight. The api layer answers 401 and nothing is recorded.
    /// - [`DomainError::UnknownPayoutReference`] — a disbursement outcome
    ///   against a reference we never dispatched. Recorded as failed for a
    ///   human to look at: the money is real even though the attribution is
    ///   not.
    pub async fn execute(
        &self,
        raw_body: &[u8],
        signature: &str,
    ) -> Result<WebhookOutcome, UseCaseError> {
        let now = self.clock.now();

        // Fails closed: an unverifiable body is never recorded, never parsed,
        // and never acted on.
        let event = self.gateway.verify_and_read(raw_body, signature)?;

        let claim = self
            .events
            .claim(
                PaymentProvider::Monnify,
                &event.reference,
                &event.event_type,
                &String::from_utf8_lossy(raw_body),
                true,
                now,
            )
            .await?;

        if claim == WebhookClaim::AlreadySeen {
            return Ok(WebhookOutcome::Duplicate);
        }

        if event.kind == PayoutEventKind::Other {
            // A verified event we have no action for. Marking it processed is
            // honest: we saw it and chose nothing, rather than leaving it
            // looking unhandled forever.
            self.events
                .mark_processed(PaymentProvider::Monnify, &event.reference, now)
                .await?;
            return Ok(WebhookOutcome::Ignored);
        }

        match self.settle_or_compensate(&event).await {
            Ok(outcome) => {
                self.events
                    .mark_processed(PaymentProvider::Monnify, &event.reference, now)
                    .await?;
                Ok(outcome)
            }
            Err(error) => {
                // Record why before returning. A failure nobody can see is a
                // withdrawal nobody can find.
                self.events
                    .mark_failed(
                        PaymentProvider::Monnify,
                        &event.reference,
                        &error.to_string(),
                    )
                    .await?;
                Err(error)
            }
        }
    }

    /// Resolve the withdrawal, then settle or compensate it under lock.
    async fn settle_or_compensate(
        &self,
        event: &PayoutEvent,
    ) -> Result<WebhookOutcome, UseCaseError> {
        let now = self.clock.now();

        let idempotency_key: IdempotencyKey =
            event
                .reference
                .parse()
                .map_err(|_| DomainError::UnknownPayoutReference {
                    reference: event.reference.clone(),
                })?;

        let debit = self
            .ledger
            .find_by_idempotency_key(idempotency_key)
            .await?
            .ok_or_else(|| DomainError::UnknownPayoutReference {
                reference: event.reference.clone(),
            })?;

        // A cheap early exit before touching the outbox or opening a
        // transaction — the common case for a redelivery this claim did not
        // catch (a genuinely new webhook id for an already-handled reference).
        if debit.status() != TransactionStatus::Pending {
            return Ok(WebhookOutcome::Duplicate);
        }

        let payload_json = self
            .outbox
            .find_payout_payload_by_debit_transaction(debit.id())
            .await?
            .ok_or_else(|| {
                DomainError::Storage(format!(
                    "no payout payload enqueued for debit transaction {}",
                    debit.id()
                ))
            })?;
        let payload: PayoutPayload = serde_json::from_str(&payload_json).map_err(|error| {
            DomainError::Storage(format!("could not decode a payout payload: {error}"))
        })?;

        let resolution = match event.kind {
            PayoutEventKind::Succeeded => SettleResolution::Settled {
                provider_reference: event.reference.clone(),
            },
            PayoutEventKind::Failed => SettleResolution::Failed {
                reason: PayoutFailureReason::ProviderError,
            },
            PayoutEventKind::Other => {
                // Filtered out by `execute` before this method is ever called.
                unreachable!("Other events never reach settle_or_compensate")
            }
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
            SettleApplied::Settled => WebhookOutcome::Settled,
            SettleApplied::Compensated => WebhookOutcome::Compensated,
            SettleApplied::AlreadyResolved => WebhookOutcome::Duplicate,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallet::testing::{
        FakeLedgerRepository, FakeOutbox, FakePayoutWebhookGateway, FakeWalletUnitOfWork,
        FakeWebhookEventStore, SharedEvents, SharedStore, Store,
    };
    use kudicall_common::{
        Currency, LedgerAccountId, LedgerTransactionId, Money, TestClock, UserId,
    };
    use kudicall_domain::wallet::entity::{LedgerAccount, Wallet};
    use kudicall_domain::wallet::service::withdrawal::{
        PayoutDestination, Withdrawal as DomainWithdrawal,
    };
    use kudicall_domain::wallet::value_object::LedgerAccountKind;
    use rust_decimal::dec;
    use std::sync::Mutex;

    fn now() -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(1_786_000_000, 0).expect("a valid instant")
    }

    fn naira(amount: rust_decimal::Decimal) -> Money {
        Money::new(amount, Currency::Ngn).expect("within the scale bound")
    }

    struct Fixture {
        handler: HandleMonnifyWebhook,
        store: SharedStore,
        events: SharedEvents,
        wallet_account: LedgerAccountId,
        debit_transaction_id: LedgerTransactionId,
        reference: String,
    }

    /// A store holding one already-dispatched withdrawal: a pending debit
    /// transaction plus the outbox payload `WithdrawFunds` would have
    /// enqueued for it.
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

        // Mirror `WalletTx::append`'s bookkeeping directly on the store, since
        // this fixture builds the pending debit without going through
        // `WithdrawFunds` itself.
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
        store
            .outbox
            .push(kudicall_domain::wallet::port::OutboxMessage::new(
                kudicall_common::OutboxMessageId::generate(),
                kudicall_domain::wallet::port::OutboxMessageKind::Payout,
                serde_json::to_string(&payload).expect("serialises"),
                now(),
            ));

        let store: SharedStore = Arc::new(Mutex::new(store));
        let events: SharedEvents = Arc::new(Mutex::new(Vec::new()));
        let clock = Arc::new(TestClock::new(now()));
        let reference = key.as_uuid().to_string();

        let handler = HandleMonnifyWebhook::new(
            Arc::new(FakePayoutWebhookGateway::returning(PayoutEvent {
                provider: PaymentProvider::Monnify,
                reference: reference.clone(),
                kind: PayoutEventKind::Succeeded,
                event_type: "SUCCESSFUL_DISBURSEMENT".to_string(),
            })),
            Arc::new(FakeWebhookEventStore::new(Arc::clone(&events))),
            Arc::new(FakeLedgerRepository::new(Arc::clone(&store))),
            Arc::new(FakeOutbox::new(Arc::clone(&store))),
            Arc::new(FakeWalletUnitOfWork::new(Arc::clone(&store))),
            clock,
            Arc::new(crate::wallet::testing::FakeRealtimePublisher::default()),
        );

        Fixture {
            handler,
            store,
            events,
            wallet_account,
            debit_transaction_id,
            reference,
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

    fn event(fixture: &Fixture, kind: PayoutEventKind) -> PayoutEvent {
        PayoutEvent {
            provider: PaymentProvider::Monnify,
            reference: fixture.reference.clone(),
            kind,
            event_type: match kind {
                PayoutEventKind::Succeeded => "SUCCESSFUL_DISBURSEMENT",
                PayoutEventKind::Failed => "FAILED_DISBURSEMENT",
                PayoutEventKind::Other => "OTHER",
            }
            .to_string(),
        }
    }

    fn handler_with(fixture: &Fixture, event: PayoutEvent) -> HandleMonnifyWebhook {
        HandleMonnifyWebhook::new(
            Arc::new(FakePayoutWebhookGateway::returning(event)),
            Arc::new(FakeWebhookEventStore::new(Arc::new(Mutex::new(Vec::new())))),
            Arc::new(FakeLedgerRepository::new(Arc::clone(&fixture.store))),
            Arc::new(FakeOutbox::new(Arc::clone(&fixture.store))),
            Arc::new(FakeWalletUnitOfWork::new(Arc::clone(&fixture.store))),
            Arc::new(TestClock::new(now())),
            Arc::new(crate::wallet::testing::FakeRealtimePublisher::default()),
        )
    }

    #[tokio::test]
    async fn a_successful_disbursement_posts_the_pending_debit() {
        let fixture = fixture(dec!(10_000));

        let outcome = fixture
            .handler
            .execute(b"{}", "signature")
            .await
            .expect("handled");

        assert_eq!(outcome, WebhookOutcome::Settled);
        assert_eq!(status_of(&fixture), TransactionStatus::Posted);
        // 1010 total debited (1000 + 10 fee) from the wallet's 10,000 opening.
        assert_eq!(
            balance_of(&fixture, fixture.wallet_account),
            naira(dec!(8990.00))
        );
        let events = fixture.events.lock().expect("not poisoned");
        assert_eq!(events[0].status, "processed");
    }

    #[tokio::test]
    async fn a_failed_disbursement_archives_the_pending_debit_and_refunds_nothing() {
        // The debit was never posted, so the money never left — archiving it
        // is enough. Nothing is credited back, because nothing was deducted
        // from the posted snapshot in the first place.
        let fixture = fixture(dec!(10_000));
        let failed = event(&fixture, PayoutEventKind::Failed);
        let handler = handler_with(&fixture, failed);

        let outcome = handler.execute(b"{}", "signature").await.expect("handled");

        assert_eq!(outcome, WebhookOutcome::Compensated);
        assert_eq!(status_of(&fixture), TransactionStatus::Archived);
        assert_eq!(
            balance_of(&fixture, fixture.wallet_account),
            naira(dec!(10_000.00)),
            "the snapshot never moved, so archiving alone restores spendability"
        );
    }

    #[tokio::test]
    async fn a_redelivered_event_is_recognised_by_the_claim_and_settles_nothing_twice() {
        let fixture = fixture(dec!(10_000));

        fixture
            .handler
            .execute(b"{}", "signature")
            .await
            .expect("first delivery");
        let second = fixture
            .handler
            .execute(b"{}", "signature")
            .await
            .expect("redelivery");

        assert_eq!(second, WebhookOutcome::Duplicate);
        assert_eq!(
            balance_of(&fixture, fixture.wallet_account),
            naira(dec!(8990.00)),
            "the second delivery must not settle again"
        );
    }

    #[tokio::test]
    async fn a_disbursement_against_an_unknown_reference_is_recorded_for_a_human() {
        let fixture = fixture(dec!(10_000));
        let unknown = PayoutEvent {
            provider: PaymentProvider::Monnify,
            reference: uuid::Uuid::new_v4().to_string(),
            kind: PayoutEventKind::Succeeded,
            event_type: "SUCCESSFUL_DISBURSEMENT".to_string(),
        };
        let handler = handler_with(&fixture, unknown);

        let refused = handler.execute(b"{}", "signature").await;
        assert!(matches!(
            refused,
            Err(UseCaseError::Domain(
                DomainError::UnknownPayoutReference { .. }
            ))
        ));
    }

    #[tokio::test]
    async fn an_unrecognised_event_type_is_recorded_and_ignored() {
        let fixture = fixture(dec!(10_000));
        let other = event(&fixture, PayoutEventKind::Other);
        let handler = handler_with(&fixture, other);

        let outcome = handler.execute(b"{}", "signature").await.expect("handled");

        assert_eq!(outcome, WebhookOutcome::Ignored);
        assert_eq!(status_of(&fixture), TransactionStatus::Pending);
    }

    #[tokio::test]
    async fn an_unverifiable_body_is_never_recorded() {
        let events: SharedEvents = Arc::new(Mutex::new(Vec::new()));
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let handler = HandleMonnifyWebhook::new(
            Arc::new(FakePayoutWebhookGateway::rejecting()),
            Arc::new(FakeWebhookEventStore::new(Arc::clone(&events))),
            Arc::new(FakeLedgerRepository::new(Arc::clone(&store))),
            Arc::new(FakeOutbox::new(Arc::clone(&store))),
            Arc::new(FakeWalletUnitOfWork::new(store)),
            Arc::new(TestClock::new(now())),
            Arc::new(crate::wallet::testing::FakeRealtimePublisher::default()),
        );

        let refused = handler.execute(b"{}", "not-a-signature").await;
        assert!(matches!(
            refused,
            Err(UseCaseError::Domain(DomainError::InvalidWebhookSignature))
        ));
        assert!(
            events.lock().expect("not poisoned").is_empty(),
            "an unverified body is not evidence of anything and must leave no row"
        );
    }

    #[tokio::test]
    async fn a_successful_disbursement_publishes_balance_updated_to_the_withdrawing_user() {
        let fixture = fixture(dec!(10_000));
        let realtime = Arc::new(crate::wallet::testing::FakeRealtimePublisher::default());
        let handler = HandleMonnifyWebhook::new(
            Arc::new(FakePayoutWebhookGateway::returning(PayoutEvent {
                provider: PaymentProvider::Monnify,
                reference: fixture.reference.clone(),
                kind: PayoutEventKind::Succeeded,
                event_type: "SUCCESSFUL_DISBURSEMENT".to_string(),
            })),
            Arc::new(FakeWebhookEventStore::new(Arc::new(Mutex::new(Vec::new())))),
            Arc::new(FakeLedgerRepository::new(Arc::clone(&fixture.store))),
            Arc::new(FakeOutbox::new(Arc::clone(&fixture.store))),
            Arc::new(FakeWalletUnitOfWork::new(Arc::clone(&fixture.store))),
            Arc::new(TestClock::new(now())),
            realtime.clone(),
        );

        handler.execute(b"{}", "signature").await.expect("handled");

        let published = realtime.published.lock().unwrap();
        assert_eq!(
            published.len(),
            2,
            "BalanceUpdated + TransactionNotification"
        );
        assert!(matches!(
            published[0].1,
            kudicall_domain::realtime::RealtimeEvent::BalanceUpdated { new_balance, .. }
                if new_balance == naira(dec!(8990.00))
        ));
    }
}

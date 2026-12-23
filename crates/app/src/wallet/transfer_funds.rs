//! `TransferFunds` (P7-09): move money from one user's wallet to another's.

use std::sync::Arc;

use kudicall_common::{
    Clock, ConversationId, IdempotencyKey, LedgerTransactionId, Money, OutboxMessageId, UserId,
};
use kudicall_domain::error::DomainError;
use kudicall_domain::messaging::ChatTransferPayload;
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};

use kudicall_domain::wallet::invariant::non_negative;
use kudicall_domain::wallet::port::{
    IdempotencyOutcome, OutboxMessage, OutboxMessageKind, RequestFingerprint, WalletUnitOfWork,
};
use kudicall_domain::wallet::service::transfer;
use kudicall_domain::wallet::value_object::InitiatedVia;
use serde::{Deserialize, Serialize};

use crate::error::UseCaseError;
use crate::wallet::shared::{
    decode_receipt, encode_receipt, load_account, open_wallet_for, snapshot_for,
};

/// The endpoint an idempotency key is scoped to. A key reused against a
/// different endpoint is a conflict, not a replay.
const WALLET_ENDPOINT: &str = "POST /v1/wallet/transfer";
const CHAT_ENDPOINT: &str = "POST /v1/messaging/conversations/{id}/transfers";

/// Where a transfer was initiated and which post-commit projection it needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferContext {
    /// Ordinary wallet transfer with no chat message.
    Wallet,
    /// Chat transfer that must enqueue one money-sent timeline instruction.
    Chat {
        /// Conversation in which both users were authorized.
        conversation_id: ConversationId,
        /// Optional sender-supplied context.
        note: Option<String>,
    },
}

impl TransferContext {
    fn endpoint(&self) -> &'static str {
        match self {
            Self::Wallet => WALLET_ENDPOINT,
            Self::Chat { .. } => CHAT_ENDPOINT,
        }
    }
}

/// A request to move money between two users' wallets.
pub struct TransferCommand {
    /// The paying user.
    pub sender: UserId,
    /// The receiving user.
    pub recipient: UserId,
    /// How much to move. Its currency selects both wallets.
    pub amount: Money,
    /// The client's key for this attempt.
    pub idempotency_key: IdempotencyKey,
    /// A fingerprint of the request, so a key reused for a *different* transfer
    /// is refused rather than answered with the first one's result.
    pub fingerprint: RequestFingerprint,
    /// Wallet-only or chat-projected execution.
    pub context: TransferContext,
}

/// What a completed transfer produced.
///
/// This is also exactly what is cached for replay: the api layer renders a
/// fresh receipt and a replayed one through the same conversion, so a retry
/// cannot receive a differently-shaped answer than the original.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferReceipt {
    /// The ledger transaction that recorded the movement.
    pub transaction_id: LedgerTransactionId,
    /// The user who received the money.
    pub recipient: UserId,
    /// The amount moved.
    pub amount: Money,
    /// The sender's balance after the movement.
    pub sender_balance: Money,
    /// The recipient's balance after the movement.
    pub recipient_balance: Money,
}

/// Whether this call moved money or replayed an earlier answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferOutcome {
    /// The movement happened in this call.
    Executed(TransferReceipt),
    /// This key had already completed; the stored receipt is returned verbatim
    /// and **no** money moved.
    Replayed(TransferReceipt),
}

/// Move funds between two user wallets.
pub struct TransferFunds {
    unit_of_work: Arc<dyn WalletUnitOfWork>,
    clock: Arc<dyn Clock>,
    realtime: Arc<dyn RealtimePublisher>,
}

impl TransferFunds {
    /// Build the use case.
    pub fn new(
        unit_of_work: Arc<dyn WalletUnitOfWork>,
        clock: Arc<dyn Clock>,
        realtime: Arc<dyn RealtimePublisher>,
    ) -> Self {
        Self {
            unit_of_work,
            clock,
            realtime,
        }
    }

    /// Execute a transfer.
    ///
    /// # Transaction boundary
    ///
    /// One transaction covers **everything**: the idempotency claim, opening the
    /// recipient's wallet if they have none, the balance lock, the sufficiency
    /// check, the ledger entries, both snapshot updates, and the record of the
    /// response to replay. There is no external call anywhere in it, and there
    /// is nothing left outside it — a transfer is settled the moment it commits,
    /// unlike a withdrawal, which only becomes real when a provider says so.
    ///
    /// The claim being *inside* the transaction is what makes a retry safe: if
    /// anything below fails, the claim rolls back with the entries and the
    /// client's next attempt starts cleanly instead of being told its request is
    /// still in flight while no money ever moved.
    ///
    /// # Locking
    ///
    /// Both snapshots are taken in one call, which sorts them by account id.
    /// Two people transferring to each other at the same moment therefore queue
    /// rather than deadlock.
    ///
    /// # Errors
    ///
    /// - [`UseCaseError::IdempotencyConflict`] if the key was reused with a
    ///   different request.
    /// - [`UseCaseError::IdempotencyInFlight`] if an earlier attempt with this
    ///   key is still running.
    /// - [`UseCaseError::WalletNotFound`] if the sender has no wallet in the
    ///   amount's currency.
    /// - [`DomainError::InsufficientFunds`] if the spendable balance is too low.
    /// - [`DomainError::SelfTransfer`] if sender and recipient are the same.
    pub async fn execute(&self, command: TransferCommand) -> Result<TransferOutcome, UseCaseError> {
        // Cheap and certain, before a transaction is opened for it.
        if command.sender == command.recipient {
            return Err(DomainError::SelfTransfer.into());
        }

        let currency = command.amount.currency();
        let now = self.clock.now();
        let mut tx = self.unit_of_work.begin().await?;

        match tx
            .claim_idempotency(
                command.sender,
                command.idempotency_key,
                command.context.endpoint(),
                &command.fingerprint,
            )
            .await?
        {
            IdempotencyOutcome::Started => {}
            IdempotencyOutcome::Succeeded(response) => {
                let receipt = decode_receipt(&response)?;
                return Ok(TransferOutcome::Replayed(receipt));
            }
            IdempotencyOutcome::InProgress => return Err(UseCaseError::IdempotencyInFlight),
            IdempotencyOutcome::Conflict => return Err(UseCaseError::IdempotencyConflict),
            IdempotencyOutcome::Failed => {
                // Unreachable on this path: a failed attempt rolls its claim
                // back with everything else, so no `failed` row can exist for a
                // transfer. Reaching here means something outside this use case
                // wrote one, and guessing which way to go with money on the line
                // is worse than stopping.
                return Err(DomainError::Storage(
                    "idempotency claim is in the failed state on a transactional path".to_string(),
                )
                .into());
            }
        }

        let sender_wallet = tx.find_wallet(command.sender, currency).await?.ok_or(
            UseCaseError::WalletNotFound {
                user_id: command.sender,
                currency,
            },
        )?;

        // The recipient may never have held money before. Their wallet is opened
        // inside this same transaction, so it cannot exist without the credit
        // that created it (owner decision, 2026-08-09).
        let recipient_wallet = match tx.find_wallet(command.recipient, currency).await? {
            Some(wallet) => wallet,
            None => open_wallet_for(&mut tx, command.recipient, currency).await?,
        };

        let sender_account = load_account(&mut tx, sender_wallet.account_id()).await?;
        let recipient_account = load_account(&mut tx, recipient_wallet.account_id()).await?;

        // Lock before check. Both rows in one call, so the ordering is the
        // adapter's to get right and not every caller's.
        let mut snapshots = tx
            .lock_snapshots(&[sender_account.id(), recipient_account.id()])
            .await?;

        let pending_debits = tx.pending_debits(sender_account.id()).await?;
        let posted = snapshot_for(&snapshots, sender_account.id())?.balance();
        let available = sender_wallet.available_balance(posted, pending_debits)?;
        // `Money` has no ordering by design — comparing across currencies is a
        // question with no answer — so sufficiency is a subtraction, which
        // checks the currencies as it goes.
        if (available - command.amount)
            .map_err(DomainError::from)?
            .is_negative()
        {
            return Err(DomainError::InsufficientFunds {
                balance: available,
                required: command.amount,
            }
            .into());
        }

        let transaction = transfer::build(
            &sender_account,
            &recipient_account,
            command.amount,
            InitiatedVia::Api,
        )?
        .initiated_by(command.sender)
        .idempotency_key(command.idempotency_key)
        .post(LedgerTransactionId::generate(), now)?;

        let sequences = tx.append(&transaction).await?;

        for (entry, seq) in transaction.entries().iter().zip(sequences) {
            let account = if entry.account_id() == sender_account.id() {
                &sender_account
            } else {
                &recipient_account
            };
            let effect = account.signed_effect(entry.direction(), entry.amount())?;
            let snapshot = snapshots
                .iter_mut()
                .find(|snapshot| snapshot.account_id() == entry.account_id())
                .ok_or(DomainError::AccountNotFound)?;

            // The domain's own non-negative rule, checked before the balance is
            // moved and before the database gets a chance to object. Both exist
            // on purpose: this one produces `InsufficientFunds` carrying the
            // numbers a caller can act on, the database's trigger is the
            // backstop for a use case that forgot to ask.
            non_negative::check(account, snapshot.balance(), effect)?;
            snapshot.apply(seq, effect, now)?;
            tx.save_snapshot(snapshot).await?;
        }

        let receipt = TransferReceipt {
            transaction_id: transaction.id(),
            recipient: command.recipient,
            amount: command.amount,
            sender_balance: snapshot_for(&snapshots, sender_account.id())?.balance(),
            recipient_balance: snapshot_for(&snapshots, recipient_account.id())?.balance(),
        };

        if let TransferContext::Chat {
            conversation_id,
            note,
        } = &command.context
        {
            let payload = ChatTransferPayload {
                conversation_id: *conversation_id,
                sender_id: command.sender,
                recipient_id: command.recipient,
                transaction_id: receipt.transaction_id,
                amount: receipt.amount,
                note: note.clone(),
            };
            let encoded =
                crate::messaging::dispatch_chat_transfer_messages::encode_payload(&payload)?;
            tx.enqueue_outbox(&OutboxMessage::new(
                OutboxMessageId::generate(),
                OutboxMessageKind::ChatTransferMessage,
                encoded,
                now,
            ))
            .await?;
        }

        tx.complete_idempotency(
            command.sender,
            command.idempotency_key,
            encode_receipt(&receipt)?,
        )
        .await?;

        tx.commit().await?;

        // Best-effort, after commit, to both sides.
        for (user_id, new_balance) in [
            (command.sender, receipt.sender_balance),
            (command.recipient, receipt.recipient_balance),
        ] {
            if let Err(e) = self
                .realtime
                .publish(
                    user_id,
                    RealtimeEvent::BalanceUpdated {
                        new_balance,
                        transaction_kind: "transfer".to_string(),
                        amount: receipt.amount,
                        transaction_id: receipt.transaction_id,
                    },
                )
                .await
            {
                tracing::warn!("failed to publish BalanceUpdated event: {e}");
            }
            if let Err(e) = self
                .realtime
                .publish(
                    user_id,
                    RealtimeEvent::TransactionNotification {
                        transaction_kind: "transfer".to_string(),
                        amount: receipt.amount,
                        description: format!("Transfer of {}", receipt.amount),
                        transaction_id: receipt.transaction_id,
                    },
                )
                .await
            {
                tracing::warn!("failed to publish TransactionNotification event: {e}");
            }
        }

        Ok(TransferOutcome::Executed(receipt))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallet::testing::{FakeWalletUnitOfWork, SharedStore, Store};
    use kudicall_common::{Currency, LedgerAccountId, TestClock, WalletId};
    use kudicall_domain::wallet::entity::{LedgerAccount, Wallet};
    use rust_decimal::dec;
    use std::sync::Mutex;

    fn naira(amount: rust_decimal::Decimal) -> Money {
        Money::new(amount, Currency::Ngn).expect("test amount is within the scale bound")
    }

    fn clock() -> Arc<TestClock> {
        Arc::new(TestClock::new(
            chrono::DateTime::from_timestamp(1_786_000_000, 0).expect("a valid instant"),
        ))
    }

    /// A user with a wallet holding `opening`.
    fn funded(store: &mut Store, opening: Money) -> UserId {
        let user_id = UserId::generate();
        let account =
            LedgerAccount::user_wallet(LedgerAccountId::generate(), user_id, opening.currency());
        let wallet =
            Wallet::open(WalletId::generate(), user_id, &account).expect("wallet opens on it");
        store.with_wallet(wallet, account, opening);
        user_id
    }

    fn account_of(store: &Store, user_id: UserId) -> LedgerAccountId {
        store
            .wallets
            .iter()
            .find(|wallet| wallet.user_id() == user_id)
            .expect("the user has a wallet")
            .account_id()
    }

    struct Fixture {
        store: SharedStore,
        use_case: TransferFunds,
        sender: UserId,
        recipient: UserId,
    }

    fn fixture(sender_opening: rust_decimal::Decimal) -> Fixture {
        let mut store = Store::default();
        let sender = funded(&mut store, naira(sender_opening));
        let recipient = funded(&mut store, naira(dec!(0)));
        let store: SharedStore = Arc::new(Mutex::new(store));

        Fixture {
            use_case: TransferFunds::new(
                Arc::new(FakeWalletUnitOfWork::new(Arc::clone(&store))),
                clock(),
                Arc::new(crate::wallet::testing::FakeRealtimePublisher::default()),
            ),
            store,
            sender,
            recipient,
        }
    }

    fn command(fixture: &Fixture, amount: rust_decimal::Decimal) -> TransferCommand {
        TransferCommand {
            sender: fixture.sender,
            recipient: fixture.recipient,
            amount: naira(amount),
            idempotency_key: IdempotencyKey::generate(),
            fingerprint: RequestFingerprint::new("transfer-1"),
            context: TransferContext::Wallet,
        }
    }

    fn balances(fixture: &Fixture) -> (Money, Money) {
        let store = fixture.store.lock().expect("the store is not poisoned");
        (
            store
                .balance(account_of(&store, fixture.sender))
                .expect("sender snapshot"),
            store
                .balance(account_of(&store, fixture.recipient))
                .expect("recipient snapshot"),
        )
    }

    #[tokio::test]
    async fn a_transfer_moves_the_money_and_reports_the_new_balance() {
        let fixture = fixture(dec!(1000));

        let outcome = fixture
            .use_case
            .execute(command(&fixture, dec!(250)))
            .await
            .expect("the transfer succeeds");

        let receipt = match outcome {
            TransferOutcome::Executed(receipt) => receipt,
            other => panic!("expected an executed transfer, got {other:?}"),
        };
        assert_eq!(receipt.amount, naira(dec!(250)));
        assert_eq!(receipt.sender_balance, naira(dec!(750)));
        assert_eq!(receipt.recipient, fixture.recipient);

        assert_eq!(balances(&fixture), (naira(dec!(750)), naira(dec!(250))));
        assert!(
            fixture.store.lock().unwrap().outbox.is_empty(),
            "wallet transfers do not create chat delivery work"
        );
    }

    #[tokio::test]
    async fn a_chat_transfer_commits_one_delivery_instruction_with_the_ledger() {
        let fixture = fixture(dec!(1000));
        let conversation_id = ConversationId::generate();
        let mut command = command(&fixture, dec!(250));
        command.context = TransferContext::Chat {
            conversation_id,
            note: Some("Lunch".to_string()),
        };

        let outcome = fixture
            .use_case
            .execute(command)
            .await
            .expect("chat transfer succeeds");
        let receipt = match outcome {
            TransferOutcome::Executed(receipt) => receipt,
            other => panic!("expected executed transfer, got {other:?}"),
        };

        let store = fixture.store.lock().unwrap();
        assert_eq!(store.outbox.len(), 1);
        assert_eq!(
            store.outbox[0].kind(),
            OutboxMessageKind::ChatTransferMessage
        );
        let payload: serde_json::Value = serde_json::from_str(store.outbox[0].payload()).unwrap();
        assert_eq!(payload["conversation_id"], conversation_id.to_string());
        assert_eq!(payload["sender_id"], fixture.sender.to_string());
        assert_eq!(payload["recipient_id"], fixture.recipient.to_string());
        assert_eq!(
            payload["transaction_id"],
            receipt.transaction_id.to_string()
        );
        assert_eq!(payload["note"], "Lunch");
    }

    #[tokio::test]
    async fn wallet_and_chat_transfers_do_not_share_an_idempotency_scope() {
        let fixture = fixture(dec!(1000));
        let first = command(&fixture, dec!(100));
        let key = first.idempotency_key;
        fixture
            .use_case
            .execute(first)
            .await
            .expect("wallet transfer");

        let conflict = fixture
            .use_case
            .execute(TransferCommand {
                sender: fixture.sender,
                recipient: fixture.recipient,
                amount: naira(dec!(100)),
                idempotency_key: key,
                fingerprint: RequestFingerprint::new("transfer-1"),
                context: TransferContext::Chat {
                    conversation_id: ConversationId::generate(),
                    note: None,
                },
            })
            .await;

        assert!(matches!(conflict, Err(UseCaseError::IdempotencyConflict)));
        assert!(fixture.store.lock().unwrap().outbox.is_empty());
    }

    #[tokio::test]
    async fn a_retried_key_replays_the_receipt_and_moves_nothing() {
        let fixture = fixture(dec!(1000));
        let command = command(&fixture, dec!(100));
        let key = command.idempotency_key;

        let first = fixture
            .use_case
            .execute(command)
            .await
            .expect("first attempt");
        let second = fixture
            .use_case
            .execute(TransferCommand {
                sender: fixture.sender,
                recipient: fixture.recipient,
                amount: naira(dec!(100)),
                idempotency_key: key,
                fingerprint: RequestFingerprint::new("transfer-1"),
                context: TransferContext::Wallet,
            })
            .await
            .expect("second attempt");

        match (first, second) {
            (TransferOutcome::Executed(executed), TransferOutcome::Replayed(replayed)) => {
                assert_eq!(executed, replayed, "a replay must be the same receipt");
            }
            other => panic!("expected execute then replay, got {other:?}"),
        }

        // The decisive assertion: 900, not 800.
        assert_eq!(balances(&fixture), (naira(dec!(900)), naira(dec!(100))));
    }

    #[tokio::test]
    async fn the_same_key_for_a_different_amount_is_a_conflict() {
        let fixture = fixture(dec!(1000));
        let command = command(&fixture, dec!(100));
        let key = command.idempotency_key;
        fixture.use_case.execute(command).await.expect("first");

        let conflict = fixture
            .use_case
            .execute(TransferCommand {
                sender: fixture.sender,
                recipient: fixture.recipient,
                amount: naira(dec!(999)),
                idempotency_key: key,
                fingerprint: RequestFingerprint::new("transfer-2-different"),
                context: TransferContext::Wallet,
            })
            .await;

        assert!(matches!(conflict, Err(UseCaseError::IdempotencyConflict)));
        assert_eq!(balances(&fixture), (naira(dec!(900)), naira(dec!(100))));
    }

    #[tokio::test]
    async fn an_overdraft_is_refused_and_nothing_is_written() {
        let fixture = fixture(dec!(50));

        let refused = fixture.use_case.execute(command(&fixture, dec!(500))).await;

        assert!(matches!(
            refused,
            Err(UseCaseError::Domain(DomainError::InsufficientFunds { .. }))
        ));
        assert_eq!(balances(&fixture), (naira(dec!(50)), naira(dec!(0))));

        let store = fixture.store.lock().expect("the store is not poisoned");
        assert!(
            store.transactions.is_empty(),
            "a refused transfer must leave no ledger transaction"
        );
        assert!(
            store.claims.is_empty(),
            "and must not strand its idempotency claim"
        );
    }

    #[tokio::test]
    async fn a_transfer_to_oneself_is_refused_before_a_transaction_is_opened() {
        let fixture = fixture(dec!(1000));
        let refused = fixture
            .use_case
            .execute(TransferCommand {
                sender: fixture.sender,
                recipient: fixture.sender,
                amount: naira(dec!(10)),
                idempotency_key: IdempotencyKey::generate(),
                fingerprint: RequestFingerprint::new("self"),
                context: TransferContext::Wallet,
            })
            .await;

        assert!(matches!(
            refused,
            Err(UseCaseError::Domain(DomainError::SelfTransfer))
        ));
    }

    #[tokio::test]
    async fn a_recipient_with_no_wallet_gets_one() {
        let mut store = Store::default();
        let sender = funded(&mut store, naira(dec!(500)));
        let recipient = UserId::generate();
        let store: SharedStore = Arc::new(Mutex::new(store));
        let use_case = TransferFunds::new(
            Arc::new(FakeWalletUnitOfWork::new(Arc::clone(&store))),
            clock(),
            Arc::new(crate::wallet::testing::FakeRealtimePublisher::default()),
        );

        use_case
            .execute(TransferCommand {
                sender,
                recipient,
                amount: naira(dec!(120)),
                idempotency_key: IdempotencyKey::generate(),
                fingerprint: RequestFingerprint::new("first-money"),
                context: TransferContext::Wallet,
            })
            .await
            .expect("the recipient's wallet is opened on the way");

        let store = store.lock().expect("the store is not poisoned");
        let opened = store
            .wallets
            .iter()
            .find(|wallet| wallet.user_id() == recipient)
            .expect("the recipient now has a wallet");
        assert_eq!(
            store.balance(opened.account_id()),
            Some(naira(dec!(120))),
            "and the money landed in it"
        );
    }

    #[tokio::test]
    async fn a_sender_with_no_wallet_is_told_so() {
        let mut store = Store::default();
        let recipient = funded(&mut store, naira(dec!(0)));
        let store: SharedStore = Arc::new(Mutex::new(store));
        let use_case = TransferFunds::new(
            Arc::new(FakeWalletUnitOfWork::new(Arc::clone(&store))),
            clock(),
            Arc::new(crate::wallet::testing::FakeRealtimePublisher::default()),
        );

        let refused = use_case
            .execute(TransferCommand {
                sender: UserId::generate(),
                recipient,
                amount: naira(dec!(10)),
                idempotency_key: IdempotencyKey::generate(),
                fingerprint: RequestFingerprint::new("no-wallet"),
                context: TransferContext::Wallet,
            })
            .await;

        assert!(matches!(refused, Err(UseCaseError::WalletNotFound { .. })));
    }

    #[tokio::test]
    async fn an_in_flight_key_is_refused_rather_than_run_twice() {
        // Simulates the concurrent duplicate: a claim exists with no response.
        let fixture = fixture(dec!(1000));
        let key = IdempotencyKey::generate();
        {
            let mut store = fixture.store.lock().expect("the store is not poisoned");
            store.claims.insert(
                (fixture.sender, key),
                crate::wallet::testing::Claim {
                    endpoint: WALLET_ENDPOINT.to_string(),
                    fingerprint: "transfer-1".to_string(),
                    response: None,
                },
            );
        }

        let refused = fixture
            .use_case
            .execute(TransferCommand {
                sender: fixture.sender,
                recipient: fixture.recipient,
                amount: naira(dec!(10)),
                idempotency_key: key,
                fingerprint: RequestFingerprint::new("transfer-1"),
                context: TransferContext::Wallet,
            })
            .await;

        assert!(matches!(refused, Err(UseCaseError::IdempotencyInFlight)));
        assert_eq!(balances(&fixture), (naira(dec!(1000)), naira(dec!(0))));
    }

    #[tokio::test]
    async fn publishes_balance_updated_to_both_sender_and_recipient() {
        let fixture = fixture(dec!(1000));
        let realtime = Arc::new(crate::wallet::testing::FakeRealtimePublisher::default());
        let use_case = TransferFunds::new(
            Arc::new(FakeWalletUnitOfWork::new(Arc::clone(&fixture.store))),
            clock(),
            realtime.clone(),
        );

        let outcome = use_case
            .execute(TransferCommand {
                sender: fixture.sender,
                recipient: fixture.recipient,
                amount: naira(dec!(250)),
                idempotency_key: IdempotencyKey::generate(),
                fingerprint: RequestFingerprint::new("transfer-realtime"),
                context: TransferContext::Wallet,
            })
            .await
            .expect("the transfer succeeds");
        let receipt = match outcome {
            TransferOutcome::Executed(receipt) => receipt,
            other => panic!("expected an executed transfer, got {other:?}"),
        };
        assert_eq!(receipt.recipient_balance, naira(dec!(250)));

        let published = realtime.published.lock().unwrap();
        assert_eq!(published.len(), 4, "balance + notification, each side");

        let sender_events: Vec<_> = published
            .iter()
            .filter(|(user, _)| *user == fixture.sender)
            .collect();
        let recipient_events: Vec<_> = published
            .iter()
            .filter(|(user, _)| *user == fixture.recipient)
            .collect();
        assert_eq!(sender_events.len(), 2);
        assert_eq!(recipient_events.len(), 2);

        assert!(sender_events.iter().any(|(_, event)| matches!(
            event,
            kudicall_domain::realtime::RealtimeEvent::BalanceUpdated { new_balance, .. }
                if *new_balance == receipt.sender_balance
        )));
        assert!(recipient_events.iter().any(|(_, event)| matches!(
            event,
            kudicall_domain::realtime::RealtimeEvent::BalanceUpdated { new_balance, .. }
                if *new_balance == receipt.recipient_balance
        )));
    }

    #[tokio::test]
    async fn a_replay_publishes_nothing() {
        let fixture = fixture(dec!(1000));
        let realtime = Arc::new(crate::wallet::testing::FakeRealtimePublisher::default());
        let use_case = TransferFunds::new(
            Arc::new(FakeWalletUnitOfWork::new(Arc::clone(&fixture.store))),
            clock(),
            realtime.clone(),
        );
        let key = IdempotencyKey::generate();
        let cmd = TransferCommand {
            sender: fixture.sender,
            recipient: fixture.recipient,
            amount: naira(dec!(100)),
            idempotency_key: key,
            fingerprint: RequestFingerprint::new("transfer-replay"),
            context: TransferContext::Wallet,
        };

        use_case.execute(cmd).await.expect("first attempt");
        realtime.published.lock().unwrap().clear();

        use_case
            .execute(TransferCommand {
                sender: fixture.sender,
                recipient: fixture.recipient,
                amount: naira(dec!(100)),
                idempotency_key: key,
                fingerprint: RequestFingerprint::new("transfer-replay"),
                context: TransferContext::Wallet,
            })
            .await
            .expect("replay");

        assert!(realtime.published.lock().unwrap().is_empty());
    }
}

//! `WithdrawFunds` (P7-08): send money from a wallet to a Nigerian bank account.

use std::sync::Arc;

use kudicall_common::{Clock, IdempotencyKey, LedgerTransactionId, Money, OutboxMessageId, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::wallet::port::{
    IdempotencyOutcome, OutboxMessage, OutboxMessageKind, RequestFingerprint, WalletUnitOfWork,
};
use kudicall_domain::wallet::service::withdrawal::{PayoutDestination, PayoutInstruction};
use kudicall_domain::wallet::value_object::LedgerAccountKind;
use serde::{Deserialize, Serialize};

use crate::error::UseCaseError;
use crate::wallet::shared::{decode_receipt, encode_receipt, load_account, snapshot_for};
use crate::wallet::withdrawal_fee::WithdrawalFee;

/// The endpoint a withdrawal key is scoped to.
const ENDPOINT: &str = "POST /v1/wallet/withdraw";

/// A request to withdraw to a bank account.
///
/// **The fee is not here.** Unlike [`PayFromWallet`](crate::wallet::pay_from_wallet),
/// where the caller supplies the fee because the commerce phase decides it, the
/// withdrawal fee is the platform charging its own customer — so it comes from
/// configuration via [`WithdrawalFee`], and a client cannot propose its own
/// (ADR 0006).
pub struct WithdrawFundsCommand {
    /// The user withdrawing.
    pub user: UserId,
    /// What the user asked to receive. The wallet is debited this **plus** the
    /// fee.
    pub amount: Money,
    /// The bank account the money is going to.
    pub destination: PayoutDestination,
    /// The client's key for this attempt.
    pub idempotency_key: IdempotencyKey,
    /// A fingerprint of the request, so a key reused for a different withdrawal
    /// is refused rather than answered with the first one's result.
    pub fingerprint: RequestFingerprint,
}

/// What a withdrawal produced.
///
/// Nothing here says the money arrived — it says the money was reserved and the
/// instruction was queued. Settlement is a later, separate event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WithdrawalReceipt {
    /// The pending ledger transaction that reserved the money.
    pub transaction_id: LedgerTransactionId,
    /// What the user will receive.
    pub amount: Money,
    /// What the platform charged.
    pub fee: Money,
    /// What left the wallet: `amount + fee`.
    pub total_debited: Money,
    /// What the user can still spend, with this withdrawal already reserved.
    pub available_balance: Money,
}

/// Whether this call reserved the money or replayed an earlier answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WithdrawalOutcome {
    /// The withdrawal was accepted and queued in this call.
    Accepted(WithdrawalReceipt),
    /// This key had already completed; **no** money was reserved and **no**
    /// second payout was queued.
    Replayed(WithdrawalReceipt),
}

/// The queued payout, as the outbox stores it.
///
/// The domain deliberately keeps `serde` out, so the encoded form lives here.
/// `Money` serialises as a string (`"1000.00 NGN"`), never a JSON number — the
/// worker that decodes this is about to tell a bank how much to send.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PayoutPayload {
    /// The key the provider must see on every attempt, so a redelivery cannot
    /// pay twice.
    pub idempotency_key: IdempotencyKey,
    /// **What the user receives** — not what left their wallet. The fee is ours
    /// and is never sent to the bank.
    pub amount: Money,
    /// Nigerian bank code (NIP).
    pub bank_code: String,
    /// Ten-digit NUBAN account number.
    pub account_number: String,
    /// The pending ledger transaction this payout settles.
    pub debit_transaction_id: LedgerTransactionId,
}

impl PayoutPayload {
    /// Build the payload from the instruction the typestate produced.
    fn from_instruction(instruction: &PayoutInstruction) -> Self {
        Self {
            idempotency_key: instruction.idempotency_key(),
            amount: instruction.amount(),
            bank_code: instruction.destination().bank_code().to_string(),
            account_number: instruction.destination().account_number().to_string(),
            debit_transaction_id: instruction.debit_transaction_id(),
        }
    }
}

/// Withdraw funds from a wallet to an external bank account.
pub struct WithdrawFunds {
    unit_of_work: Arc<dyn WalletUnitOfWork>,
    fee: WithdrawalFee,
    clock: Arc<dyn Clock>,
    realtime: Arc<dyn RealtimePublisher>,
}

impl WithdrawFunds {
    /// Build the use case.
    pub fn new(
        unit_of_work: Arc<dyn WalletUnitOfWork>,
        fee: WithdrawalFee,
        clock: Arc<dyn Clock>,
        realtime: Arc<dyn RealtimePublisher>,
    ) -> Self {
        Self {
            unit_of_work,
            fee,
            clock,
            realtime,
        }
    }

    /// Reserve the money and queue the payout.
    ///
    /// # Transaction boundary
    ///
    /// One transaction covers: the idempotency claim, the lock on the wallet's
    /// balance snapshot, the sufficiency check, the ledger entries, the outbox
    /// insert, and the replay record. It does **not** cover the call to the
    /// payout provider — that happens afterwards, in the outbox worker. Holding
    /// a row lock across a network round trip exhausts the connection pool
    /// under load, and a provider call inside a transaction can succeed against
    /// a debit that then rolls back.
    ///
    /// # Why no snapshot advances here
    ///
    /// The transaction is written **pending**, not posted. A pending debit is
    /// counted by [`pending_debits`](kudicall_domain::wallet::port::WalletTx::pending_debits),
    /// so it reduces the spendable balance immediately without claiming in the
    /// journal that money has moved. The snapshot advances when the provider
    /// settles and the transaction posts. Advancing it here would state that
    /// funds left the building at the moment we merely decided to send them.
    ///
    /// # Why only the wallet's snapshot is locked
    ///
    /// The settlement and revenue snapshots are neither read nor written on
    /// this path, because nothing posts. Locking them would serialise every
    /// withdrawal in the system on two platform-wide rows for no benefit.
    ///
    /// # Idempotency
    ///
    /// Guarded twice: by the claim taken inside this transaction, and by
    /// `ledger_transactions.idempotency_key`. The second is the safety net if
    /// the application layer has a bug.
    ///
    /// # Errors
    ///
    /// - [`UseCaseError::WalletNotFound`] if the user has no wallet in the
    ///   currency.
    /// - [`DomainError::InsufficientFunds`] if the spendable balance will not
    ///   cover `amount + fee`. **The fee alone can cause this**: a user holding
    ///   exactly ₦1,000 who asks for ₦1,000 is refused (ADR 0006).
    /// - [`DomainError::CurrencyMismatch`] if the withdrawal is in a currency
    ///   the fee is not configured for.
    /// - [`UseCaseError::IdempotencyConflict`] if the key was reused with
    ///   different parameters.
    /// - [`DomainError::AccountNotFound`] if the settlement or revenue account
    ///   is not seeded for the currency.
    pub async fn execute(
        &self,
        command: WithdrawFundsCommand,
    ) -> Result<WithdrawalOutcome, UseCaseError> {
        let currency = command.amount.currency();
        let now = self.clock.now();

        // Priced before the transaction opens: a currency the fee is not
        // configured for is a refusal, and there is no reason to hold a
        // connection to discover it.
        let fee = self.fee.for_withdrawal(command.amount)?;

        let mut tx = self.unit_of_work.begin().await?;

        match tx
            .claim_idempotency(
                command.user,
                command.idempotency_key,
                ENDPOINT,
                &command.fingerprint,
            )
            .await?
        {
            IdempotencyOutcome::Started => {}
            IdempotencyOutcome::Succeeded(response) => {
                return Ok(WithdrawalOutcome::Replayed(decode_receipt(&response)?));
            }
            IdempotencyOutcome::InProgress => return Err(UseCaseError::IdempotencyInFlight),
            IdempotencyOutcome::Conflict => return Err(UseCaseError::IdempotencyConflict),
            IdempotencyOutcome::Failed => {
                return Err(DomainError::Storage(
                    "withdrawal claim is in the failed state on a transactional path".to_string(),
                )
                .into());
            }
        }

        let wallet =
            tx.find_wallet(command.user, currency)
                .await?
                .ok_or(UseCaseError::WalletNotFound {
                    user_id: command.user,
                    currency,
                })?;

        let wallet_account = load_account(&mut tx, wallet.account_id()).await?;
        let settlement = tx
            .find_platform_account(LedgerAccountKind::SettlementBank, currency)
            .await?
            .ok_or(DomainError::AccountNotFound)?;
        let revenue = tx
            .find_platform_account(LedgerAccountKind::PlatformRevenue, currency)
            .await?
            .ok_or(DomainError::AccountNotFound)?;

        // Only the wallet's snapshot: see the note on this method. The lock is
        // what stops two concurrent withdrawals both seeing enough money.
        let snapshots = tx.lock_snapshots(&[wallet_account.id()]).await?;
        let posted = snapshot_for(&snapshots, wallet_account.id())?.balance();
        let pending_debits = tx.pending_debits(wallet_account.id()).await?;
        let available = wallet.available_balance(posted, pending_debits)?;

        let withdrawal = kudicall_domain::wallet::service::withdrawal::Withdrawal::request(
            command.user,
            command.amount,
            fee,
            command.idempotency_key,
        )?;
        let total_debited = withdrawal.total_debit()?;

        let remaining = (available - total_debited).map_err(DomainError::from)?;
        if remaining.is_negative() {
            // Stated against the total, not the amount the user typed: with the
            // fee on top, the two differ, and reporting the smaller number would
            // tell the client a lie it cannot act on (ADR 0006).
            return Err(DomainError::InsufficientFunds {
                balance: available,
                required: total_debited,
            }
            .into());
        }

        let (debited, transaction) = withdrawal.debit(
            &wallet_account,
            &settlement,
            &revenue,
            LedgerTransactionId::generate(),
            now,
        )?;

        // The sequence numbers `append` returns exist to advance snapshots. This
        // path advances none — the transaction is pending — so there is nothing
        // to apply them to.
        tx.append(&transaction).await?;

        let (_dispatched, instruction) = debited.enqueue(command.destination);
        let payload = serde_json::to_string(&PayoutPayload::from_instruction(&instruction))
            .map_err(|error| {
                DomainError::Storage(format!("could not encode a payout instruction: {error}"))
            })?;
        tx.enqueue_outbox(&OutboxMessage::new(
            OutboxMessageId::generate(),
            OutboxMessageKind::Payout,
            payload,
            now,
        ))
        .await?;

        let receipt = WithdrawalReceipt {
            transaction_id: transaction.id(),
            amount: command.amount,
            fee,
            total_debited,
            available_balance: remaining,
        };

        tx.complete_idempotency(
            command.user,
            command.idempotency_key,
            encode_receipt(&receipt)?,
        )
        .await?;
        tx.commit().await?;

        // Best-effort, after commit. `available_balance`, not a posted
        // balance — see this function's own doc comment on why no snapshot
        // advances on this path.
        if let Err(e) = self
            .realtime
            .publish(
                command.user,
                RealtimeEvent::BalanceUpdated {
                    new_balance: receipt.available_balance,
                    transaction_kind: "withdrawal".to_string(),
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
                command.user,
                RealtimeEvent::TransactionNotification {
                    transaction_kind: "withdrawal".to_string(),
                    amount: receipt.amount,
                    description: format!("Withdrawal of {} requested", receipt.amount),
                    transaction_id: receipt.transaction_id,
                },
            )
            .await
        {
            tracing::warn!("failed to publish TransactionNotification event: {e}");
        }

        Ok(WithdrawalOutcome::Accepted(receipt))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wallet::testing::{FakeWalletUnitOfWork, SharedStore, Store};
    use kudicall_common::{Currency, LedgerAccountId, TestClock, WalletId};
    use kudicall_domain::wallet::entity::{LedgerAccount, Wallet};
    use kudicall_domain::wallet::value_object::{EntryDirection, TransactionStatus};
    use proptest::prelude::*;
    use rust_decimal::dec;
    use std::sync::Mutex;

    const FEE: rust_decimal::Decimal = dec!(10);

    fn naira(amount: rust_decimal::Decimal) -> Money {
        Money::new(amount, Currency::Ngn).expect("within the scale bound")
    }

    fn clock() -> Arc<TestClock> {
        Arc::new(TestClock::new(
            chrono::DateTime::from_timestamp(1_786_000_000, 0).expect("a valid instant"),
        ))
    }

    fn destination() -> PayoutDestination {
        PayoutDestination::new("058", "0123456789").expect("a valid destination")
    }

    struct Fixture {
        store: SharedStore,
        use_case: WithdrawFunds,
        user: UserId,
        wallet_account: LedgerAccountId,
    }

    fn platform(kind: LedgerAccountKind) -> LedgerAccount {
        LedgerAccount::platform(LedgerAccountId::generate(), kind, Currency::Ngn)
            .expect("a platform account")
    }

    fn fixture(opening: rust_decimal::Decimal) -> Fixture {
        let mut store = Store::default();

        let user = UserId::generate();
        let account = LedgerAccount::user_wallet(LedgerAccountId::generate(), user, Currency::Ngn);
        let wallet_account = account.id();
        let wallet = Wallet::open(WalletId::generate(), user, &account).expect("opens");
        store.with_wallet(wallet, account, naira(opening));

        store.with_platform_account(
            platform(LedgerAccountKind::SettlementBank),
            Money::zero(Currency::Ngn),
        );
        store.with_platform_account(
            platform(LedgerAccountKind::PlatformRevenue),
            Money::zero(Currency::Ngn),
        );

        let store: SharedStore = Arc::new(Mutex::new(store));
        Fixture {
            use_case: WithdrawFunds::new(
                Arc::new(FakeWalletUnitOfWork::new(Arc::clone(&store))),
                WithdrawalFee::flat(naira(FEE)).expect("a valid fee"),
                clock(),
                Arc::new(crate::wallet::testing::FakeRealtimePublisher::default()),
            ),
            store,
            user,
            wallet_account,
        }
    }

    fn command(fixture: &Fixture, amount: rust_decimal::Decimal) -> WithdrawFundsCommand {
        WithdrawFundsCommand {
            user: fixture.user,
            amount: naira(amount),
            destination: destination(),
            idempotency_key: IdempotencyKey::generate(),
            fingerprint: RequestFingerprint::new("withdraw-1"),
        }
    }

    fn accepted(outcome: WithdrawalOutcome) -> WithdrawalReceipt {
        match outcome {
            WithdrawalOutcome::Accepted(receipt) => receipt,
            other => panic!("expected an accepted withdrawal, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_withdrawal_debits_the_amount_plus_the_fee() {
        let fixture = fixture(dec!(10_000));

        let receipt = accepted(
            fixture
                .use_case
                .execute(command(&fixture, dec!(1000)))
                .await
                .expect("the withdrawal is accepted"),
        );

        assert_eq!(receipt.amount, naira(dec!(1000)));
        assert_eq!(receipt.fee, naira(FEE));
        assert_eq!(receipt.total_debited, naira(dec!(1010)));
        assert_eq!(receipt.available_balance, naira(dec!(8990)));
    }

    #[tokio::test]
    async fn the_debit_is_pending_so_the_posted_balance_does_not_move_yet() {
        // The money is reserved, not gone. It leaves the snapshot when the
        // provider settles; saying so now would claim a movement that has not
        // happened.
        let fixture = fixture(dec!(10_000));

        fixture
            .use_case
            .execute(command(&fixture, dec!(1000)))
            .await
            .expect("the withdrawal is accepted");

        let store = fixture.store.lock().expect("not poisoned");
        assert_eq!(store.transactions.len(), 1);
        assert_eq!(store.transactions[0].status(), TransactionStatus::Pending);
        assert_eq!(
            store.balance(fixture.wallet_account),
            Some(naira(dec!(10_000))),
            "the posted balance is untouched until settlement"
        );
    }

    #[tokio::test]
    async fn the_queued_payout_carries_what_the_user_receives_not_what_left_the_wallet() {
        // Sending amount + fee would pay the user their own fee back and leave
        // the platform short by it on every withdrawal.
        let fixture = fixture(dec!(10_000));

        fixture
            .use_case
            .execute(command(&fixture, dec!(1000)))
            .await
            .expect("the withdrawal is accepted");

        let store = fixture.store.lock().expect("not poisoned");
        assert_eq!(store.outbox.len(), 1);
        assert_eq!(store.outbox[0].kind(), OutboxMessageKind::Payout);

        let payload: PayoutPayload =
            serde_json::from_str(store.outbox[0].payload()).expect("the payload decodes");
        assert_eq!(payload.amount, naira(dec!(1000)));
        assert_eq!(payload.bank_code, "058");
        assert_eq!(payload.account_number, "0123456789");
        assert_eq!(payload.debit_transaction_id, store.transactions[0].id());
    }

    #[tokio::test]
    async fn the_fee_alone_can_make_a_withdrawal_unaffordable() {
        // ADR 0006: a user holding exactly ₦1,000 who asks for ₦1,000 is
        // refused, because the fee is charged on top.
        let fixture = fixture(dec!(1000));

        let refused = fixture
            .use_case
            .execute(command(&fixture, dec!(1000)))
            .await;

        match refused {
            Err(UseCaseError::Domain(DomainError::InsufficientFunds { balance, required })) => {
                assert_eq!(balance, naira(dec!(1000)));
                assert_eq!(
                    required,
                    naira(dec!(1010)),
                    "the shortfall must be stated against the total, not the amount typed"
                );
            }
            other => panic!("expected insufficient funds, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_refused_withdrawal_queues_no_payout_and_releases_its_claim() {
        let fixture = fixture(dec!(100));

        let refused = fixture
            .use_case
            .execute(command(&fixture, dec!(5000)))
            .await;

        assert!(matches!(
            refused,
            Err(UseCaseError::Domain(DomainError::InsufficientFunds { .. }))
        ));
        let store = fixture.store.lock().expect("not poisoned");
        assert!(store.transactions.is_empty());
        assert!(store.outbox.is_empty(), "no payout was queued");
        assert!(store.claims.is_empty(), "and the claim was released");
    }

    #[tokio::test]
    async fn a_retried_key_replays_and_queues_exactly_one_payout() {
        let fixture = fixture(dec!(10_000));
        let first_command = command(&fixture, dec!(1000));
        let key = first_command.idempotency_key;

        let first = fixture
            .use_case
            .execute(first_command)
            .await
            .expect("the first attempt is accepted");
        let second = fixture
            .use_case
            .execute(WithdrawFundsCommand {
                user: fixture.user,
                amount: naira(dec!(1000)),
                destination: destination(),
                idempotency_key: key,
                fingerprint: RequestFingerprint::new("withdraw-1"),
            })
            .await
            .expect("the retry is answered");

        match (first, second) {
            (WithdrawalOutcome::Accepted(accepted), WithdrawalOutcome::Replayed(replayed)) => {
                assert_eq!(accepted, replayed);
            }
            other => panic!("expected accept then replay, got {other:?}"),
        }

        let store = fixture.store.lock().expect("not poisoned");
        assert_eq!(store.transactions.len(), 1, "one reservation");
        assert_eq!(store.outbox.len(), 1, "and one payout, not two");
    }

    /// The debits and the credits of a transaction, each summed.
    fn legs(transaction: &kudicall_domain::wallet::entity::LedgerTransaction) -> (Money, Money) {
        let mut debits = Money::zero(Currency::Ngn);
        let mut credits = Money::zero(Currency::Ngn);
        for entry in transaction.entries() {
            let side = match entry.direction() {
                EntryDirection::Debit => &mut debits,
                EntryDirection::Credit => &mut credits,
            };
            *side = (*side + entry.amount()).expect("one currency throughout");
        }
        (debits, credits)
    }

    proptest! {
        /// The boundary between accepted and refused is `amount + fee`, and on
        /// the accepted side the money is conserved: what leaves the wallet
        /// equals what the bank is told to send plus what the platform keeps.
        #[test]
        fn a_withdrawal_reserves_exactly_the_amount_plus_the_fee_or_is_refused(
            opening in 0i64..10_000_000,
            amount in 1i64..10_000_000,
        ) {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .build()
                .expect("a current-thread runtime");

            runtime.block_on(async move {
                let opening = rust_decimal::Decimal::from(opening);
                let amount = rust_decimal::Decimal::from(amount);
                let total = amount + FEE;

                let fixture = fixture(opening);
                let outcome = fixture.use_case.execute(command(&fixture, amount)).await;
                let store = fixture.store.lock().expect("not poisoned");

                if opening >= total {
                    let receipt = match outcome {
                        Ok(WithdrawalOutcome::Accepted(receipt)) => receipt,
                        other => {
                            prop_assert!(false, "{opening} covers {total} but got {other:?}");
                            unreachable!()
                        }
                    };

                    prop_assert_eq!(receipt.total_debited, naira(total));
                    prop_assert_eq!(receipt.available_balance, naira(opening - total));
                    prop_assert_eq!(store.transactions.len(), 1);
                    prop_assert_eq!(store.outbox.len(), 1);

                    let (debits, credits) = legs(&store.transactions[0]);
                    prop_assert_eq!(debits, naira(total), "the wallet is debited the total");
                    prop_assert_eq!(debits, credits, "and the legs balance");

                    let payload: PayoutPayload = serde_json::from_str(store.outbox[0].payload())
                        .expect("the payload decodes");
                    prop_assert_eq!(
                        payload.amount,
                        naira(amount),
                        "the bank is told the amount, never the total"
                    );
                } else {
                    // Bound first: `prop_assert!` stringifies its expression
                    // into a format string, and the `{ .. }` of a struct
                    // pattern is not one.
                    let refused = matches!(
                        outcome,
                        Err(UseCaseError::Domain(DomainError::InsufficientFunds { .. }))
                    );
                    prop_assert!(refused, "{opening} cannot cover {total}");
                    prop_assert!(store.transactions.is_empty(), "nothing was written");
                    prop_assert!(store.outbox.is_empty(), "and no payout was queued");
                }

                Ok(())
            })?;
        }
    }

    #[tokio::test]
    async fn a_user_with_no_wallet_is_told_so_rather_than_given_one() {
        // Withdrawing from an account that has never existed is a mistake, not
        // a first step — the same reasoning as paying from one.
        let mut store = Store::default();
        store.with_platform_account(
            platform(LedgerAccountKind::SettlementBank),
            Money::zero(Currency::Ngn),
        );
        store.with_platform_account(
            platform(LedgerAccountKind::PlatformRevenue),
            Money::zero(Currency::Ngn),
        );
        let store: SharedStore = Arc::new(Mutex::new(store));

        let refused = WithdrawFunds::new(
            Arc::new(FakeWalletUnitOfWork::new(Arc::clone(&store))),
            WithdrawalFee::flat(naira(FEE)).expect("a valid fee"),
            clock(),
            Arc::new(crate::wallet::testing::FakeRealtimePublisher::default()),
        )
        .execute(WithdrawFundsCommand {
            user: UserId::generate(),
            amount: naira(dec!(500)),
            destination: destination(),
            idempotency_key: IdempotencyKey::generate(),
            fingerprint: RequestFingerprint::new("withdraw-x"),
        })
        .await;

        assert!(matches!(refused, Err(UseCaseError::WalletNotFound { .. })));
    }

    #[tokio::test]
    async fn publishes_balance_updated_using_the_available_not_posted_balance() {
        let fixture = fixture(dec!(10_000));
        let realtime = Arc::new(crate::wallet::testing::FakeRealtimePublisher::default());
        let use_case = WithdrawFunds::new(
            Arc::new(FakeWalletUnitOfWork::new(Arc::clone(&fixture.store))),
            WithdrawalFee::flat(naira(FEE)).expect("a valid fee"),
            clock(),
            realtime.clone(),
        );

        let receipt = accepted(
            use_case
                .execute(command(&fixture, dec!(1000)))
                .await
                .expect("the withdrawal is accepted"),
        );

        let published = realtime.published.lock().unwrap();
        assert_eq!(published.len(), 2);
        assert_eq!(published[0].0, fixture.user);
        assert_eq!(
            published[0].1,
            kudicall_domain::realtime::RealtimeEvent::BalanceUpdated {
                new_balance: receipt.available_balance,
                transaction_kind: "withdrawal".to_string(),
                amount: receipt.amount,
                transaction_id: receipt.transaction_id,
            }
        );
    }

    #[tokio::test]
    async fn a_refused_withdrawal_publishes_nothing() {
        let fixture = fixture(dec!(100));
        let realtime = Arc::new(crate::wallet::testing::FakeRealtimePublisher::default());
        let use_case = WithdrawFunds::new(
            Arc::new(FakeWalletUnitOfWork::new(Arc::clone(&fixture.store))),
            WithdrawalFee::flat(naira(FEE)).expect("a valid fee"),
            clock(),
            realtime.clone(),
        );

        use_case
            .execute(command(&fixture, dec!(5000)))
            .await
            .expect_err("insufficient funds");

        assert!(realtime.published.lock().unwrap().is_empty());
    }
}

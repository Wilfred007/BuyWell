//! End-to-end tests for withdrawing to Stellar: `WithdrawFunds::execute_stellar`
//! writes the debit and the outbox message, and `DispatchStellarPayouts` sends it.
//!
//! Wired together rather than tested apart, because the property that matters lives
//! in the join: the message the first writes is the one the second decodes, and
//! **money is refunded only when the second can prove the payment never happened**.

use std::num::NonZeroU32;
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Utc};
use kudicall_common::{
    Currency, IdempotencyKey, LedgerAccountId, LedgerTransactionId, Money, OutboxMessageId,
    TestClock, UserId,
};
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::entity::{LedgerAccount, Wallet};
use kudicall_domain::wallet::port::{
    OutboxMessageKind, RequestFingerprint, StellarPayoutRejection, StellarPayoutResult,
};
use kudicall_domain::wallet::value_object::{
    LedgerAccountKind, StellarAddress, StellarMemo, StellarPayoutDestination, StellarTxHash,
    TransactionStatus,
};
use rust_decimal::{dec, Decimal};

use crate::error::UseCaseError;
use crate::wallet::dispatch_outbox_payouts::DispatchOutboxPayouts;
use crate::wallet::dispatch_stellar_payouts::{DispatchStellarPayouts, StellarDispatchReport};
use crate::wallet::outbox_backoff::OutboxBackoff;
use crate::wallet::testing::{
    FakeLedgerRepository, FakePayoutProvider, FakeRealtimePublisher, FakeStellarPayoutSender,
    FakeWalletUnitOfWork, FakeWorkerOutbox, SharedStore, Store,
};
use crate::wallet::withdraw_funds::{
    WithdrawFunds, WithdrawFundsCommand, WithdrawToStellarCommand, WithdrawalOutcome,
};
use crate::wallet::withdrawal_fee::WithdrawalFee;

const PLATFORM: &str = "GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN7";
const RECIPIENT: &str = "GBRPYHIL2CI3FNQ4BXLFMNDLFJUNPU2HY3ZMFSHONUCEOASW7QC7OX2H";
const HASH: &str = "3389e9f0f1a65f19736cacf544c2e825313e8447f569233bb8db39aa607c8889";

fn t0() -> DateTime<Utc> {
    DateTime::from_timestamp(1_786_000_000, 0).expect("a valid instant")
}

fn usd(amount: Decimal) -> Money {
    Money::new(amount, Currency::Usd).expect("within the scale bound")
}

fn naira(amount: Decimal) -> Money {
    Money::new(amount, Currency::Ngn).expect("within the scale bound")
}

fn destination() -> StellarPayoutDestination {
    StellarPayoutDestination::new(
        StellarAddress::parse(RECIPIENT).unwrap(),
        StellarMemo::Id(555),
    )
    .unwrap()
}

/// Two attempts, then dead: base 2s, cap 60s.
fn backoff() -> OutboxBackoff {
    OutboxBackoff::new(
        NonZeroU32::new(2).unwrap(),
        NonZeroU32::new(60).unwrap(),
        NonZeroU32::new(2).unwrap(),
    )
}

struct Fixture {
    store: SharedStore,
    clock: Arc<TestClock>,
    withdraw: WithdrawFunds,
    outbox: FakeWorkerOutbox,
    user_id: UserId,
    wallet_account: LedgerAccountId,
}

/// A USD wallet holding `opening`, a $1 Stellar fee, and the NGN bank fee still in
/// place — so the two rails are configured side by side, as they would be live.
fn fixture(opening: Decimal, stellar_enabled: bool) -> Fixture {
    let user_id = UserId::generate();
    let mut store = Store::default();

    let account = LedgerAccount::user_wallet(LedgerAccountId::generate(), user_id, Currency::Usd);
    let wallet_account = account.id();
    let wallet =
        Wallet::open(kudicall_common::WalletId::generate(), user_id, &account).expect("opens");
    store.with_wallet(wallet, account, usd(opening));

    for currency in [Currency::Usd, Currency::Ngn] {
        for kind in [
            LedgerAccountKind::SettlementBank,
            LedgerAccountKind::PlatformRevenue,
        ] {
            store.with_platform_account(
                LedgerAccount::platform(LedgerAccountId::generate(), kind, currency)
                    .expect("a platform account"),
                Money::zero(currency),
            );
        }
    }

    let store: SharedStore = Arc::new(Mutex::new(store));
    let clock = Arc::new(TestClock::new(t0()));

    let mut withdraw = WithdrawFunds::new(
        Arc::new(FakeWalletUnitOfWork::new(Arc::clone(&store))),
        WithdrawalFee::flat(naira(dec!(10))).unwrap(),
        clock.clone(),
        Arc::new(FakeRealtimePublisher::default()),
    );
    if stellar_enabled {
        withdraw = withdraw.with_stellar(
            WithdrawalFee::flat(usd(dec!(1))).unwrap(),
            StellarAddress::parse(PLATFORM).unwrap(),
        );
    }

    Fixture {
        store,
        clock,
        withdraw,
        outbox: FakeWorkerOutbox::new(),
        user_id,
        wallet_account,
    }
}

fn command(f: &Fixture, amount: Money) -> WithdrawToStellarCommand {
    WithdrawToStellarCommand {
        user: f.user_id,
        amount,
        destination: destination(),
        idempotency_key: IdempotencyKey::generate(),
        fingerprint: RequestFingerprint::new("stellar-withdrawal"),
    }
}

/// Withdraw 50 USD and hand the resulting outbox message to the worker's queue, the
/// way the real outbox does.
async fn withdraw_fifty(f: &Fixture) -> OutboxMessageId {
    f.withdraw
        .execute_stellar(command(f, usd(dec!(50))))
        .await
        .expect("accepted");
    let message = f.store.lock().unwrap().outbox[0].clone();
    f.outbox
        .seed(message.id(), message.kind(), message.payload(), t0());
    message.id()
}

fn dispatcher(f: &Fixture, sender: Arc<FakeStellarPayoutSender>) -> DispatchStellarPayouts {
    DispatchStellarPayouts::new(
        Arc::new(f.outbox.clone()),
        sender,
        Arc::new(FakeLedgerRepository::new(Arc::clone(&f.store))),
        Arc::new(FakeWalletUnitOfWork::new(Arc::clone(&f.store))),
        backoff(),
        f.clock.clone(),
        Arc::new(FakeRealtimePublisher::default()),
    )
}

fn settled() -> Result<StellarPayoutResult, String> {
    Ok(StellarPayoutResult::Settled {
        tx_hash: StellarTxHash::parse(HASH).unwrap(),
    })
}

fn debit_status(f: &Fixture) -> TransactionStatus {
    f.store.lock().unwrap().transactions[0].status()
}

fn posted_balance(f: &Fixture) -> Money {
    f.store.lock().unwrap().balance(f.wallet_account).unwrap()
}

// ── WithdrawFunds::execute_stellar ────────────────────────────────────────

#[tokio::test]
async fn a_stellar_withdrawal_reserves_the_money_and_queues_one_stellar_payout() {
    let f = fixture(dec!(100), true);

    let outcome = f
        .withdraw
        .execute_stellar(command(&f, usd(dec!(50))))
        .await
        .expect("accepted");

    let WithdrawalOutcome::Accepted(receipt) = outcome else {
        panic!("expected an accepted withdrawal");
    };
    assert_eq!(receipt.amount, usd(dec!(50)));
    assert_eq!(receipt.fee, usd(dec!(1)), "the USD fee, not the naira one");
    assert_eq!(receipt.total_debited, usd(dec!(51)));
    assert_eq!(receipt.available_balance, usd(dec!(49)));

    // Reserved, not moved: pending, and the posted snapshot has not changed.
    assert_eq!(debit_status(&f), TransactionStatus::Pending);
    assert_eq!(posted_balance(&f), usd(dec!(100)));

    let store = f.store.lock().unwrap();
    assert_eq!(store.outbox.len(), 1);
    assert_eq!(store.outbox[0].kind(), OutboxMessageKind::StellarPayout);
    let payload = store.outbox[0].payload();
    assert!(payload.contains(RECIPIENT));
    assert!(payload.contains("\"memo\":\"555\""), "{payload}");
    assert!(!payload.contains("bank_code"), "{payload}");
}

#[tokio::test]
async fn the_recipient_is_sent_the_amount_not_the_amount_plus_the_fee() {
    let f = fixture(dec!(100), true);
    withdraw_fifty(&f).await;
    let sender = Arc::new(FakeStellarPayoutSender::new(vec![settled()]));

    dispatcher(&f, sender.clone()).run_once(10).await.unwrap();

    let sent = sender.sent.lock().unwrap();
    assert_eq!(sent[0].amount(), usd(dec!(50)));
    assert_eq!(sent[0].destination(), &destination());
}

#[tokio::test]
async fn withdrawing_to_the_platforms_own_deposit_account_is_refused_and_writes_nothing() {
    let f = fixture(dec!(100), true);
    let mut cmd = command(&f, usd(dec!(50)));
    cmd.destination =
        StellarPayoutDestination::new(StellarAddress::parse(PLATFORM).unwrap(), StellarMemo::None)
            .unwrap();

    let refused = f.withdraw.execute_stellar(cmd).await;

    assert!(matches!(
        refused,
        Err(UseCaseError::Domain(DomainError::InvalidPayoutDestination))
    ));
    let store = f.store.lock().unwrap();
    assert!(store.outbox.is_empty() && store.transactions.is_empty());
}

#[tokio::test]
async fn a_naira_amount_cannot_be_sent_to_stellar_and_writes_nothing() {
    let f = fixture(dec!(100), true);

    let refused = f
        .withdraw
        .execute_stellar(command(&f, naira(dec!(5000))))
        .await;

    assert!(
        matches!(
            refused,
            Err(UseCaseError::Domain(DomainError::CurrencyMismatch { .. }))
        ),
        "{refused:?}"
    );
    let store = f.store.lock().unwrap();
    assert!(store.outbox.is_empty() && store.transactions.is_empty());
}

#[tokio::test]
async fn stellar_withdrawals_refuse_everything_until_they_are_switched_on() {
    let f = fixture(dec!(100), false);

    let refused = f.withdraw.execute_stellar(command(&f, usd(dec!(50)))).await;

    assert!(matches!(
        refused,
        Err(UseCaseError::Domain(DomainError::Storage(_)))
    ));
    assert!(f.store.lock().unwrap().outbox.is_empty());
}

#[tokio::test]
async fn the_fee_counts_toward_what_the_user_must_hold() {
    // $50 on its own is covered by $50; with the $1 fee it is not.
    let f = fixture(dec!(50), true);

    let refused = f.withdraw.execute_stellar(command(&f, usd(dec!(50)))).await;

    assert!(matches!(
        refused,
        Err(UseCaseError::Domain(DomainError::InsufficientFunds { .. }))
    ));
    assert!(f.store.lock().unwrap().outbox.is_empty());
}

#[tokio::test]
async fn the_same_key_twice_reserves_once() {
    let f = fixture(dec!(100), true);
    let cmd = command(&f, usd(dec!(50)));
    let replay = WithdrawToStellarCommand {
        user: cmd.user,
        amount: cmd.amount,
        destination: cmd.destination.clone(),
        idempotency_key: cmd.idempotency_key,
        fingerprint: cmd.fingerprint.clone(),
    };

    f.withdraw.execute_stellar(cmd).await.expect("first");
    let second = f.withdraw.execute_stellar(replay).await.expect("second");

    assert!(matches!(second, WithdrawalOutcome::Replayed(_)));
    assert_eq!(
        f.store.lock().unwrap().outbox.len(),
        1,
        "no second payout queued"
    );
}

#[tokio::test]
async fn the_bank_rail_still_works_beside_it() {
    let f = fixture(dec!(100), true);
    // A naira wallet for the same user, so a bank withdrawal has somewhere to come from.
    {
        let mut store = f.store.lock().unwrap();
        let account =
            LedgerAccount::user_wallet(LedgerAccountId::generate(), f.user_id, Currency::Ngn);
        let wallet =
            Wallet::open(kudicall_common::WalletId::generate(), f.user_id, &account).unwrap();
        store.with_wallet(wallet, account, naira(dec!(10_000)));
    }

    let outcome = f
        .withdraw
        .execute(WithdrawFundsCommand {
            user: f.user_id,
            amount: naira(dec!(1000)),
            destination: kudicall_domain::wallet::service::withdrawal::PayoutDestination::new(
                "058",
                "0123456789",
            )
            .unwrap(),
            idempotency_key: IdempotencyKey::generate(),
            fingerprint: RequestFingerprint::new("bank-withdrawal"),
        })
        .await
        .expect("accepted");

    let WithdrawalOutcome::Accepted(receipt) = outcome else {
        panic!("expected accepted");
    };
    assert_eq!(receipt.fee, naira(dec!(10)), "the naira fee, untouched");
    assert_eq!(
        f.store.lock().unwrap().outbox[0].kind(),
        OutboxMessageKind::Payout
    );
}

// ── DispatchStellarPayouts: when money moves and when it is refunded ──────

#[tokio::test]
async fn a_confirmed_payment_posts_the_debit_and_records_the_hash() {
    let f = fixture(dec!(100), true);
    let id = withdraw_fifty(&f).await;
    let sender = Arc::new(FakeStellarPayoutSender::new(vec![settled()]));

    let report = dispatcher(&f, sender).run_once(10).await.unwrap();

    assert_eq!(report.settled, 1);
    assert_eq!(debit_status(&f), TransactionStatus::Posted);
    assert_eq!(posted_balance(&f), usd(dec!(49)), "100 - 50 - 1 fee");
    assert!(f.outbox.is_dispatched(id));
}

#[tokio::test]
async fn a_proven_failure_refunds_the_user() {
    let f = fixture(dec!(100), true);
    let id = withdraw_fifty(&f).await;
    let sender = Arc::new(FakeStellarPayoutSender::new(vec![Ok(
        StellarPayoutResult::Rejected(StellarPayoutRejection::DestinationCannotReceive),
    )]));

    let report = dispatcher(&f, sender).run_once(10).await.unwrap();

    assert_eq!(report.compensated, 1);
    assert_eq!(debit_status(&f), TransactionStatus::Archived);
    assert_eq!(posted_balance(&f), usd(dec!(100)), "nothing ever left");
    assert!(
        f.outbox.is_dispatched(id),
        "an answer, even a refusal, ends delivery"
    );
}

#[tokio::test]
async fn a_payment_still_in_flight_is_never_refunded() {
    let f = fixture(dec!(100), true);
    let id = withdraw_fifty(&f).await;
    let sender = Arc::new(FakeStellarPayoutSender::new(vec![Ok(
        StellarPayoutResult::Pending { tx_hash: None },
    )]));

    let report = dispatcher(&f, sender).run_once(10).await.unwrap();

    assert_eq!(report.still_pending, 1);
    assert_eq!(
        debit_status(&f),
        TransactionStatus::Pending,
        "reserved, not refunded"
    );
    assert!(!f.outbox.is_dispatched(id));
    assert!(
        f.outbox.next_attempt_at(id).is_some(),
        "rescheduled to look again"
    );
}

#[tokio::test]
async fn a_send_that_errors_is_never_refunded() {
    let f = fixture(dec!(100), true);
    let id = withdraw_fifty(&f).await;
    let sender = Arc::new(FakeStellarPayoutSender::new(vec![Err(
        "connection reset".into()
    )]));

    let report = dispatcher(&f, sender).run_once(10).await.unwrap();

    assert_eq!(report.retried, 1);
    assert_eq!(debit_status(&f), TransactionStatus::Pending);
    assert!(f.outbox.next_attempt_at(id).is_some());
}

#[tokio::test]
async fn running_out_of_attempts_while_unsure_leaves_the_debit_pending_for_a_person() {
    // THE safety property. The payment may have landed on-chain; refunding the user
    // would pay them twice. Dead means "stop and ask", not "give up and refund".
    let f = fixture(dec!(100), true);
    let id = withdraw_fifty(&f).await;
    let sender = Arc::new(FakeStellarPayoutSender::new(vec![
        Ok(StellarPayoutResult::Pending { tx_hash: None }),
        Ok(StellarPayoutResult::Pending { tx_hash: None }),
    ]));
    let worker = dispatcher(&f, sender);

    worker.run_once(10).await.unwrap();
    f.clock.advance(Duration::seconds(120));
    let second = worker.run_once(10).await.unwrap();

    assert_eq!(second.dead, 1);
    assert!(f.outbox.is_dead(id));
    assert_eq!(debit_status(&f), TransactionStatus::Pending, "NOT refunded");
    assert_eq!(posted_balance(&f), usd(dec!(100)));
}

#[tokio::test]
async fn running_out_of_attempts_on_errors_is_just_as_unrefunded() {
    let f = fixture(dec!(100), true);
    let id = withdraw_fifty(&f).await;
    let sender = Arc::new(FakeStellarPayoutSender::new(vec![
        Err("timeout".into()),
        Err("timeout".into()),
    ]));
    let worker = dispatcher(&f, sender);

    worker.run_once(10).await.unwrap();
    f.clock.advance(Duration::seconds(120));
    worker.run_once(10).await.unwrap();

    assert!(f.outbox.is_dead(id));
    assert_eq!(debit_status(&f), TransactionStatus::Pending);
}

#[tokio::test]
async fn a_retry_after_pending_sends_the_same_instruction_and_can_settle() {
    let f = fixture(dec!(100), true);
    withdraw_fifty(&f).await;
    let sender = Arc::new(FakeStellarPayoutSender::new(vec![
        Ok(StellarPayoutResult::Pending { tx_hash: None }),
        settled(),
    ]));
    let worker = dispatcher(&f, sender.clone());

    worker.run_once(10).await.unwrap();
    f.clock.advance(Duration::seconds(120));
    let second = worker.run_once(10).await.unwrap();

    assert_eq!(second.settled, 1);
    assert_eq!(debit_status(&f), TransactionStatus::Posted);
    let sent = sender.sent.lock().unwrap();
    assert_eq!(sent.len(), 2);
    assert_eq!(
        sent[0], sent[1],
        "the retry is the same payment, carrying the same idempotency key"
    );
}

#[tokio::test]
async fn a_malformed_message_is_abandoned_without_a_refund() {
    let f = fixture(dec!(100), true);
    withdraw_fifty(&f).await;
    let bad = OutboxMessageId::generate();
    f.outbox.seed(
        bad,
        OutboxMessageKind::StellarPayout,
        "{\"not\":\"a payout\"}",
        t0(),
    );
    let sender = Arc::new(FakeStellarPayoutSender::new(vec![settled()]));

    let report = dispatcher(&f, sender).run_once(10).await.unwrap();

    assert_eq!(report.dead, 1);
    assert!(f.outbox.is_dead(bad));
    assert_eq!(
        report.settled, 1,
        "the good message in the same batch still went"
    );
}

#[tokio::test]
async fn the_two_workers_never_touch_each_others_messages() {
    let f = fixture(dec!(100), true);
    let id = withdraw_fifty(&f).await;

    // The bank worker must not claim a Stellar message — it would decode it as a bank
    // instruction, fail, and abandon a payment it has no business with.
    let bank_worker = DispatchOutboxPayouts::new(
        Arc::new(f.outbox.clone()),
        Arc::new(FakePayoutProvider::returning(
            kudicall_domain::wallet::port::PayoutAcknowledgement::new(
                "x",
                kudicall_domain::wallet::port::PayoutStatus::Settled,
            ),
        )),
        Arc::new(FakeLedgerRepository::new(Arc::clone(&f.store))),
        Arc::new(FakeWalletUnitOfWork::new(Arc::clone(&f.store))),
        backoff(),
        f.clock.clone(),
        Arc::new(FakeRealtimePublisher::default()),
    );
    assert_eq!(bank_worker.run_once(10).await.unwrap().claimed, 0);
    assert!(!f.outbox.is_dead(id));

    // And the reverse: a bank message is invisible to the Stellar worker.
    f.outbox.seed(
        OutboxMessageId::generate(),
        OutboxMessageKind::Payout,
        "{}",
        t0(),
    );
    let sender = Arc::new(FakeStellarPayoutSender::new(vec![settled()]));
    let report = dispatcher(&f, sender).run_once(10).await.unwrap();
    assert_eq!(
        report,
        StellarDispatchReport {
            claimed: 1,
            settled: 1,
            ..StellarDispatchReport::default()
        }
    );
}

/// Keep a reference so the helper is not flagged unused if a test above is removed.
#[allow(dead_code)]
fn _uses(_: LedgerTransactionId) {}

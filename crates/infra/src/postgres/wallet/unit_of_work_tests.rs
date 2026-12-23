//! Tests for `PgWalletUnitOfWork` — the transactional money path (O3d).
//!
//! What is asserted here is atomicity and lock discipline: a movement commits
//! as one act or leaves nothing at all, the idempotency claim shares that fate,
//! and two accounts are always locked in the same order.

use std::str::FromStr;

use chrono::{DateTime, TimeZone, Utc};
use kudicall_common::{
    Currency, IdempotencyKey, LedgerAccountId, LedgerTransactionId, Money, OutboxMessageId, UserId,
    WalletId,
};
use kudicall_domain::wallet::entity::{LedgerAccount, LedgerTransaction, Wallet};
use kudicall_domain::wallet::port::{
    CachedResponse, IdempotencyOutcome, OutboxMessage, OutboxMessageKind, RequestFingerprint,
    WalletUnitOfWork,
};
use kudicall_domain::wallet::service::transfer;
use kudicall_domain::wallet::value_object::InitiatedVia;
use rust_decimal::Decimal;
use sqlx::PgPool;

use super::{PgWalletRepository, PgWalletUnitOfWork};
use kudicall_domain::wallet::port::WalletRepository;

const ENDPOINT: &str = "POST /v1/wallet/transfer";

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 8, 9, 12, 0, 0)
        .single()
        .expect("fixed test instant is unambiguous")
}

fn naira(amount: &str) -> Money {
    Money::new(
        Decimal::from_str(amount).expect("test amount parses"),
        Currency::Ngn,
    )
    .expect("test amount is within the scale bound")
}

fn fingerprint() -> RequestFingerprint {
    RequestFingerprint::new("transfer-1000-to-b")
}

async fn insert_user(pool: &PgPool) -> UserId {
    let id = UserId::generate();
    sqlx::query("INSERT INTO users (id, phone_number) VALUES ($1, $2)")
        .bind(id.as_uuid())
        .bind(format!(
            "+234{:010}",
            id.as_uuid().as_u128() % 1_000_000_000
        ))
        .execute(pool)
        .await
        .expect("insert user");
    id
}

/// A user with a wallet whose snapshot has been seeded to `opening`.
///
/// The balance is set directly because funding is a later slice; what these
/// tests need is an account that already holds money.
async fn funded_user(pool: &PgPool, opening: &str) -> (UserId, LedgerAccount) {
    let user_id = insert_user(pool).await;
    let account = LedgerAccount::user_wallet(LedgerAccountId::generate(), user_id, Currency::Ngn);
    let wallet =
        Wallet::open(WalletId::generate(), user_id, &account).expect("wallet opens on its account");

    PgWalletRepository::new(pool.clone())
        .create(&wallet, &account)
        .await
        .expect("create wallet");

    sqlx::query("UPDATE ledger_balance_snapshots SET balance = $2::numeric WHERE account_id = $1")
        .bind(account.id().as_uuid())
        .bind(opening)
        .execute(pool)
        .await
        .expect("seed the opening balance");

    (user_id, account)
}

fn transfer_transaction(
    from: &LedgerAccount,
    to: &LedgerAccount,
    amount: Money,
    actor: UserId,
    key: IdempotencyKey,
) -> LedgerTransaction {
    transfer::build(from, to, amount, InitiatedVia::Api)
        .expect("two distinct open accounts in one currency")
        .initiated_by(actor)
        .idempotency_key(key)
        .post(LedgerTransactionId::generate(), now())
        .expect("the legs balance")
}

/// Run one whole movement: claim, lock, append, advance snapshots, complete.
async fn run_transfer(
    uow: &PgWalletUnitOfWork,
    from: &LedgerAccount,
    to: &LedgerAccount,
    amount: Money,
    actor: UserId,
    key: IdempotencyKey,
) -> Result<(), kudicall_domain::error::DomainError> {
    let mut tx = uow.begin().await?;

    match tx
        .claim_idempotency(actor, key, ENDPOINT, &fingerprint())
        .await?
    {
        IdempotencyOutcome::Started => {}
        other => panic!("expected a fresh claim, got {other:?}"),
    }

    let mut snapshots = tx.lock_snapshots(&[from.id(), to.id()]).await?;
    let transaction = transfer_transaction(from, to, amount, actor, key);
    let sequences = tx.append(&transaction).await?;

    for (entry, seq) in transaction.entries().iter().zip(sequences) {
        let account = if entry.account_id() == from.id() {
            from
        } else {
            to
        };
        let effect = account.signed_effect(entry.direction(), entry.amount())?;
        let snapshot = snapshots
            .iter_mut()
            .find(|snapshot| snapshot.account_id() == entry.account_id())
            .expect("every touched account was locked");
        snapshot.apply(seq, effect, now())?;
        tx.save_snapshot(snapshot).await?;
    }

    tx.complete_idempotency(actor, key, CachedResponse::new(r#"{"status":"ok"}"#))
        .await?;
    tx.commit().await
}

async fn balance_of(pool: &PgPool, account: &LedgerAccount) -> String {
    sqlx::query_scalar::<_, String>(
        "SELECT balance::text FROM ledger_balance_snapshots WHERE account_id = $1",
    )
    .bind(account.id().as_uuid())
    .fetch_one(pool)
    .await
    .expect("read balance")
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_movement_commits_its_entries_snapshots_and_claim_together(pool: PgPool) {
    let (sender, from) = funded_user(&pool, "1000.0000").await;
    let (_, to) = funded_user(&pool, "0.0000").await;
    let key = IdempotencyKey::generate();

    run_transfer(
        &PgWalletUnitOfWork::new(pool.clone()),
        &from,
        &to,
        naira("250.0000"),
        sender,
        key,
    )
    .await
    .expect("the movement commits");

    assert_eq!(balance_of(&pool, &from).await, "750.0000");
    assert_eq!(balance_of(&pool, &to).await, "250.0000");

    let claim_status = sqlx::query_scalar::<_, String>(
        "SELECT status::text FROM idempotency_keys WHERE idempotency_key = $1",
    )
    .bind(key.as_uuid())
    .fetch_one(&pool)
    .await
    .expect("read the claim");
    assert_eq!(claim_status, "succeeded");

    let legs = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM ledger_entries")
        .fetch_one(&pool)
        .await
        .expect("count legs");
    assert_eq!(legs, 2);
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_abandoned_movement_releases_its_claim(pool: PgPool) {
    // The reason the claim lives inside the transaction. A movement that dies
    // half-way must not leave the client locked out of its own key while no
    // money moved.
    let (sender, from) = funded_user(&pool, "1000.0000").await;
    let (_, to) = funded_user(&pool, "0.0000").await;
    let key = IdempotencyKey::generate();
    let uow = PgWalletUnitOfWork::new(pool.clone());

    {
        let mut tx = uow.begin().await.expect("begin");
        assert_eq!(
            tx.claim_idempotency(sender, key, ENDPOINT, &fingerprint())
                .await
                .expect("claim"),
            IdempotencyOutcome::Started
        );
        let transaction = transfer_transaction(&from, &to, naira("10.0000"), sender, key);
        tx.append(&transaction).await.expect("append");
        // Dropped without commit: this is the crash.
    }

    let mut retry = uow.begin().await.expect("begin the retry");
    assert_eq!(
        retry
            .claim_idempotency(sender, key, ENDPOINT, &fingerprint())
            .await
            .expect("claim"),
        IdempotencyOutcome::Started,
        "the retry must get a clean claim, not InProgress"
    );

    let legs = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM ledger_entries")
        .fetch_one(&pool)
        .await
        .expect("count legs");
    assert_eq!(legs, 0, "the abandoned movement left no entries behind");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_replayed_key_inside_a_movement_reports_the_stored_response(pool: PgPool) {
    let (sender, from) = funded_user(&pool, "1000.0000").await;
    let (_, to) = funded_user(&pool, "0.0000").await;
    let key = IdempotencyKey::generate();
    let uow = PgWalletUnitOfWork::new(pool.clone());

    run_transfer(&uow, &from, &to, naira("100.0000"), sender, key)
        .await
        .expect("first movement");

    let mut tx = uow.begin().await.expect("begin");
    match tx
        .claim_idempotency(sender, key, ENDPOINT, &fingerprint())
        .await
        .expect("claim")
    {
        IdempotencyOutcome::Succeeded(response) => {
            assert!(response.as_str().contains("\"ok\""));
        }
        other => panic!("expected the stored response, got {other:?}"),
    }

    // And the money moved exactly once.
    assert_eq!(balance_of(&pool, &from).await, "900.0000");
}

#[sqlx::test(migrations = "../../migrations")]
async fn snapshots_are_locked_in_canonical_order_however_they_are_asked_for(pool: PgPool) {
    let (_, first) = funded_user(&pool, "0.0000").await;
    let (_, second) = funded_user(&pool, "0.0000").await;

    let mut ids = [first.id(), second.id()];
    ids.sort_by_key(|id| id.as_uuid());

    let uow = PgWalletUnitOfWork::new(pool.clone());
    let mut tx = uow.begin().await.expect("begin");

    // Asked for in reverse, with a duplicate thrown in.
    let locked = tx
        .lock_snapshots(&[ids[1], ids[0], ids[1]])
        .await
        .expect("lock");

    let locked_ids: Vec<_> = locked
        .iter()
        .map(|snapshot| snapshot.account_id())
        .collect();
    assert_eq!(
        locked_ids,
        vec![ids[0], ids[1]],
        "locking must be sorted and deduplicated regardless of the caller's order"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn locking_an_account_with_no_snapshot_is_an_error(pool: PgPool) {
    let uow = PgWalletUnitOfWork::new(pool);
    let mut tx = uow.begin().await.expect("begin");
    tx.lock_snapshots(&[LedgerAccountId::generate()])
        .await
        .expect_err("there is no row to lock");
}

#[sqlx::test(migrations = "../../migrations")]
async fn opposite_transfers_between_one_pair_do_not_deadlock(pool: PgPool) {
    // Canonical ordering is what makes this safe: both movements take the lower
    // account id first, so one waits instead of the pair deadlocking. This test
    // cannot prove the absence of a deadlock, but unordered locking fails it
    // quickly and loudly — Postgres aborts one side with 40P01.
    let (alice, alice_account) = funded_user(&pool, "1000.0000").await;
    let (bob, bob_account) = funded_user(&pool, "1000.0000").await;

    let mut handles = Vec::new();
    for round in 0..6 {
        let pool = pool.clone();
        let (from, to, actor) = if round % 2 == 0 {
            (alice_account.clone(), bob_account.clone(), alice)
        } else {
            (bob_account.clone(), alice_account.clone(), bob)
        };
        handles.push(tokio::spawn(async move {
            run_transfer(
                &PgWalletUnitOfWork::new(pool),
                &from,
                &to,
                naira("10.0000"),
                actor,
                IdempotencyKey::generate(),
            )
            .await
        }));
    }

    for handle in handles {
        handle
            .await
            .expect("task joins")
            .expect("no movement may be aborted");
    }

    // Three each way at 10 naira: both balances return to where they started.
    assert_eq!(balance_of(&pool, &alice_account).await, "1000.0000");
    assert_eq!(balance_of(&pool, &bob_account).await, "1000.0000");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_wallet_opened_inside_a_movement_disappears_if_the_movement_does(pool: PgPool) {
    // The recipient-has-no-wallet path: the wallet is created inside the same
    // transaction as the credit, so it cannot survive a movement that failed.
    let recipient = insert_user(&pool).await;
    let account = LedgerAccount::user_wallet(LedgerAccountId::generate(), recipient, Currency::Ngn);
    let wallet = Wallet::open(WalletId::generate(), recipient, &account).expect("wallet opens");

    let uow = PgWalletUnitOfWork::new(pool.clone());
    {
        let mut tx = uow.begin().await.expect("begin");
        tx.open_wallet(&wallet, &account).await.expect("open");
        // Dropped without commit.
    }

    assert!(
        PgWalletRepository::new(pool.clone())
            .find_by_user(recipient, Currency::Ngn)
            .await
            .expect("find")
            .is_none(),
        "an uncommitted wallet must not exist"
    );

    let mut tx = uow.begin().await.expect("begin");
    tx.open_wallet(&wallet, &account).await.expect("open");
    tx.commit().await.expect("commit");

    let opened = PgWalletRepository::new(pool)
        .find_by_user(recipient, Currency::Ngn)
        .await
        .expect("find")
        .expect("the committed wallet exists");
    assert_eq!(opened.account_id(), account.id());
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_database_refuses_a_negative_user_wallet_balance(pool: PgPool) {
    // The domain checks this first; this is the second opinion that catches a
    // use case which forgot to.
    let (sender, from) = funded_user(&pool, "5.0000").await;
    let (_, to) = funded_user(&pool, "0.0000").await;

    run_transfer(
        &PgWalletUnitOfWork::new(pool.clone()),
        &from,
        &to,
        naira("500.0000"),
        sender,
        IdempotencyKey::generate(),
    )
    .await
    .expect_err("a wallet may not be overdrawn");

    // And nothing was left behind by the attempt.
    assert_eq!(balance_of(&pool, &from).await, "5.0000");
    let legs = sqlx::query_scalar::<_, i64>("SELECT count(*) FROM ledger_entries")
        .fetch_one(&pool)
        .await
        .expect("count legs");
    assert_eq!(legs, 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn appended_sequences_come_back_in_entry_order(pool: PgPool) {
    let (sender, from) = funded_user(&pool, "1000.0000").await;
    let (_, to) = funded_user(&pool, "0.0000").await;

    let uow = PgWalletUnitOfWork::new(pool);
    let mut tx = uow.begin().await.expect("begin");
    let transaction = transfer_transaction(
        &from,
        &to,
        naira("10.0000"),
        sender,
        IdempotencyKey::generate(),
    );
    let sequences = tx.append(&transaction).await.expect("append");

    assert_eq!(sequences.len(), transaction.entries().len());
    assert!(
        sequences[0] < sequences[1],
        "sequences must follow entry order: {sequences:?}"
    );
}

fn payout_message() -> OutboxMessage {
    OutboxMessage::new(
        OutboxMessageId::generate(),
        OutboxMessageKind::Payout,
        r#"{"amount":"1000.0000 NGN"}"#,
        now(),
    )
}

async fn outbox_rows(pool: &PgPool) -> i64 {
    sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM outbox")
        .fetch_one(pool)
        .await
        .expect("count the outbox")
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_enqueued_payout_commits_with_the_movement(pool: PgPool) {
    let uow = PgWalletUnitOfWork::new(pool.clone());
    let mut tx = uow.begin().await.expect("begin");

    let message = payout_message();
    tx.enqueue_outbox(&message).await.expect("enqueue");
    tx.commit().await.expect("commit");

    assert_eq!(outbox_rows(&pool).await, 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_enqueued_payout_vanishes_when_the_movement_rolls_back(pool: PgPool) {
    // This is the whole reason the method is on the unit of work rather than on
    // the standalone `Outbox` port. A payout instruction that survived a
    // rolled-back debit is money sent against a wallet that was never charged.
    let uow = PgWalletUnitOfWork::new(pool.clone());
    let mut tx = uow.begin().await.expect("begin");

    tx.enqueue_outbox(&payout_message()).await.expect("enqueue");
    drop(tx);

    assert_eq!(
        outbox_rows(&pool).await,
        0,
        "the queued payout must roll back with the movement that queued it"
    );
}

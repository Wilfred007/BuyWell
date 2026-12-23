//! Tests for the ledger and wallet repositories (P7-02, P7-03).
//!
//! Every test runs against a real database created by `#[sqlx::test]`. The
//! arithmetic here is the arithmetic a user's balance is made of, so nothing is
//! stubbed: the entries are written by the adapter under test and read back
//! through it.

use chrono::{DateTime, TimeZone, Utc};
use kudicall_common::{
    Currency, IdempotencyKey, LedgerAccountId, LedgerTransactionId, Money, UserId, WalletId,
};
use kudicall_domain::wallet::entity::LedgerTransactionDraft;
use kudicall_domain::wallet::entity::{LedgerAccount, LedgerEntry, LedgerTransaction, Wallet};
use kudicall_domain::wallet::port::{LedgerRepository, WalletRepository};
use kudicall_domain::wallet::value_object::{
    EntryDirection, InitiatedVia, LedgerAccountKind, LedgerTransactionKind,
};
use rust_decimal::Decimal;
use sqlx::PgPool;
use std::str::FromStr;

use super::{PgLedgerRepository, PgWalletRepository};

/// The seeded NGN settlement float (migration `20260809000008`).
const SETTLEMENT_BANK_NGN: &str = "00000000-0000-4000-8000-000000000004";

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

/// A user with a wallet, created through the adapter under test.
async fn user_with_wallet(pool: &PgPool) -> (UserId, LedgerAccount, Wallet) {
    let user_id = insert_user(pool).await;
    let account = LedgerAccount::user_wallet(LedgerAccountId::generate(), user_id, Currency::Ngn);
    let wallet =
        Wallet::open(WalletId::generate(), user_id, &account).expect("wallet opens on its account");

    PgWalletRepository::new(pool.clone())
        .create(&wallet, &account)
        .await
        .expect("create wallet");

    (user_id, account, wallet)
}

fn settlement_account() -> LedgerAccount {
    LedgerAccount::platform(
        LedgerAccountId::from_uuid(
            uuid::Uuid::parse_str(SETTLEMENT_BANK_NGN).expect("seed id parses"),
        ),
        LedgerAccountKind::SettlementBank,
        Currency::Ngn,
    )
    .expect("the settlement float is a platform account")
}

/// Debit the wallet, credit the settlement float — the withdrawal shape.
fn two_leg_transaction(
    wallet_account: &LedgerAccount,
    amount: Money,
    posted: bool,
    key: Option<IdempotencyKey>,
) -> LedgerTransaction {
    let settlement = settlement_account();
    let mut draft =
        LedgerTransactionDraft::new(LedgerTransactionKind::Withdrawal, InitiatedVia::Api)
            .entry(
                LedgerEntry::new(wallet_account.id(), EntryDirection::Debit, amount)
                    .expect("debit"),
            )
            .entry(
                LedgerEntry::new(settlement.id(), EntryDirection::Credit, amount).expect("credit"),
            )
            .description("test movement");

    if let Some(key) = key {
        draft = draft.idempotency_key(key);
    }

    let id = LedgerTransactionId::generate();
    if posted {
        draft.post(id, now()).expect("balanced legs post")
    } else {
        draft.pending(id, now()).expect("balanced legs pend")
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn append_then_find_round_trips_every_field(pool: PgPool) {
    let (_, account, _) = user_with_wallet(&pool).await;
    let ledger = PgLedgerRepository::new(pool.clone());
    let key = IdempotencyKey::generate();
    let transaction = two_leg_transaction(&account, naira("1250.5000"), true, Some(key));

    ledger.append(&transaction).await.expect("append");

    let found = ledger
        .find(transaction.id())
        .await
        .expect("find")
        .expect("the transaction was appended");

    assert_eq!(found.id(), transaction.id());
    assert_eq!(found.kind(), transaction.kind());
    assert_eq!(found.status(), transaction.status());
    assert_eq!(found.currency(), Currency::Ngn);
    assert_eq!(found.idempotency_key(), Some(key));
    assert_eq!(found.initiated_via(), InitiatedVia::Api);
    assert_eq!(found.description(), "test movement");
    assert_eq!(found.posted_at(), transaction.posted_at());
    assert_eq!(found.entries().len(), 2);
    assert_eq!(found.entries()[0].amount(), naira("1250.5000"));
    assert_eq!(found.entries()[0].direction(), EntryDirection::Debit);
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_absent_transaction_is_none_not_an_error(pool: PgPool) {
    let ledger = PgLedgerRepository::new(pool);
    assert!(ledger
        .find(LedgerTransactionId::generate())
        .await
        .expect("find is not an error for an unknown id")
        .is_none());
}

#[sqlx::test(migrations = "../../migrations")]
async fn find_by_idempotency_key_returns_the_transaction_it_produced(pool: PgPool) {
    let (_, account, _) = user_with_wallet(&pool).await;
    let ledger = PgLedgerRepository::new(pool.clone());
    let key = IdempotencyKey::generate();
    let transaction = two_leg_transaction(&account, naira("10.0000"), true, Some(key));
    ledger.append(&transaction).await.expect("append");

    let found = ledger
        .find_by_idempotency_key(key)
        .await
        .expect("lookup")
        .expect("the key produced a transaction");
    assert_eq!(found.id(), transaction.id());

    assert!(ledger
        .find_by_idempotency_key(IdempotencyKey::generate())
        .await
        .expect("lookup")
        .is_none());
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_stale_snapshot_still_yields_the_true_balance(pool: PgPool) {
    // The snapshot is a cache. `create` leaves it at zero, and nothing in this
    // slice advances it, so every posted entry here sits *after* the high-water
    // mark — which is exactly the stale case the port promises to survive.
    let (_, account, _) = user_with_wallet(&pool).await;
    let ledger = PgLedgerRepository::new(pool.clone());

    ledger
        .append(&two_leg_transaction(
            &account,
            naira("300.0000"),
            true,
            None,
        ))
        .await
        .expect("append");

    // A user wallet is credit-normal and this transaction debits it, so the
    // balance moves down.
    assert_eq!(
        ledger.balance(account.id()).await.expect("balance"),
        naira("-300.0000")
    );
    assert_eq!(
        ledger
            .recompute_balance(account.id())
            .await
            .expect("recompute"),
        naira("-300.0000")
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn orientation_follows_the_account_normal_balance(pool: PgPool) {
    let (_, account, _) = user_with_wallet(&pool).await;
    let ledger = PgLedgerRepository::new(pool.clone());
    ledger
        .append(&two_leg_transaction(&account, naira("75.2500"), true, None))
        .await
        .expect("append");

    // Same two legs, opposite accounts: the debit-normal settlement float grows
    // on debit, so its credit leg makes it negative while the credit-normal
    // wallet's debit leg does the same. Different reasons, both correct.
    let settlement = settlement_account();
    assert_eq!(
        ledger.balance(settlement.id()).await.expect("balance"),
        naira("-75.2500")
    );
    assert_eq!(
        ledger.balance(account.id()).await.expect("balance"),
        naira("-75.2500")
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn pending_transactions_do_not_move_the_balance(pool: PgPool) {
    let (_, account, _) = user_with_wallet(&pool).await;
    let ledger = PgLedgerRepository::new(pool.clone());
    let wallets = PgWalletRepository::new(pool.clone());

    ledger
        .append(&two_leg_transaction(
            &account,
            naira("500.0000"),
            false,
            None,
        ))
        .await
        .expect("append pending");

    assert_eq!(
        ledger.balance(account.id()).await.expect("balance"),
        naira("0.0000"),
        "a pending transaction has not moved money"
    );
    assert_eq!(
        wallets
            .pending_debits(account.id())
            .await
            .expect("pending debits"),
        naira("500.0000"),
        "but it has claimed the money, so a second withdrawal must see it"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn pending_debits_are_zero_when_there_are_none(pool: PgPool) {
    let (_, account, _) = user_with_wallet(&pool).await;
    assert_eq!(
        PgWalletRepository::new(pool)
            .pending_debits(account.id())
            .await
            .expect("pending debits"),
        naira("0.0000")
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn find_platform_account_finds_the_seed_and_refuses_a_user_wallet(pool: PgPool) {
    let ledger = PgLedgerRepository::new(pool);

    let revenue = ledger
        .find_platform_account(LedgerAccountKind::PlatformRevenue, Currency::Ngn)
        .await
        .expect("lookup")
        .expect("O2 seeded the NGN revenue account");
    assert_eq!(revenue.kind(), LedgerAccountKind::PlatformRevenue);
    assert_eq!(revenue.owner_user_id(), None);

    // USD is seeded too (`20261223000002`), as its own account: a lookup by
    // currency must never hand back the NGN one.
    let usd_revenue = ledger
        .find_platform_account(LedgerAccountKind::PlatformRevenue, Currency::Usd)
        .await
        .expect("lookup")
        .expect("the Stellar rail seeded the USD revenue account");
    assert_eq!(usd_revenue.kind(), LedgerAccountKind::PlatformRevenue);
    assert_ne!(usd_revenue.id(), revenue.id());

    // A user wallet has no single platform instance, so asking is an error
    // rather than an empty answer that reads like "none exists".
    assert!(ledger
        .find_platform_account(LedgerAccountKind::UserWallet, Currency::Ngn)
        .await
        .is_err());
}

#[sqlx::test(migrations = "../../migrations")]
async fn create_writes_the_wallet_its_account_and_its_snapshot(pool: PgPool) {
    let (user_id, account, wallet) = user_with_wallet(&pool).await;
    let wallets = PgWalletRepository::new(pool.clone());
    let ledger = PgLedgerRepository::new(pool);

    let found = wallets
        .find_by_user(user_id, Currency::Ngn)
        .await
        .expect("find")
        .expect("the wallet was created");
    assert_eq!(found.id(), wallet.id());
    assert_eq!(found.account_id(), account.id());

    assert!(ledger
        .find_account(account.id())
        .await
        .expect("find account")
        .is_some());

    let snapshot = wallets
        .snapshot(account.id())
        .await
        .expect("snapshot")
        .expect("an opening snapshot exists to lock");
    assert_eq!(snapshot.balance(), naira("0.0000"));
    assert_eq!(snapshot.last_entry_seq(), 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_second_wallet_in_one_currency_leaves_nothing_behind(pool: PgPool) {
    let (user_id, _, _) = user_with_wallet(&pool).await;
    let wallets = PgWalletRepository::new(pool.clone());

    let second_account =
        LedgerAccount::user_wallet(LedgerAccountId::generate(), user_id, Currency::Ngn);
    let second_wallet = Wallet::open(WalletId::generate(), user_id, &second_account)
        .expect("wallet opens on its account");

    wallets
        .create(&second_wallet, &second_account)
        .await
        .expect_err("one wallet per user per currency");

    // The whole call rolls back, so the rejected attempt leaves no orphan
    // ledger account behind for a later balance read to trip over.
    let orphans =
        sqlx::query_scalar::<_, i64>("SELECT count(*) FROM ledger_accounts WHERE id = $1")
            .bind(second_account.id().as_uuid())
            .fetch_one(&pool)
            .await
            .expect("count orphans");
    assert_eq!(orphans, 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn snapshot_for_update_serialises_two_writers(pool: PgPool) {
    let (_, account, _) = user_with_wallet(&pool).await;
    let wallets = PgWalletRepository::new(pool.clone());

    let mut first = pool.begin().await.expect("begin first");
    wallets
        .snapshot_for_update(&mut first, account.id())
        .await
        .expect("first writer takes the lock");

    // The second writer must block until the first commits. The server decides
    // that, not a client-side timeout: cancelling an in-flight `FOR UPDATE`
    // from Rust leaves the statement running on the connection and the lock it
    // may already hold unreleased, which hangs the next writer instead of
    // failing the test.
    let mut second = pool.begin().await.expect("begin second");
    sqlx::query("SET LOCAL lock_timeout = '250ms'")
        .execute(&mut *second)
        .await
        .expect("set lock timeout");
    wallets
        .snapshot_for_update(&mut second, account.id())
        .await
        .expect_err("the second writer must wait for the first to commit");
    second.rollback().await.expect("rollback second");

    first.commit().await.expect("commit first");

    // Once the lock is released the same call succeeds.
    let mut third = pool.begin().await.expect("begin third");
    wallets
        .snapshot_for_update(&mut third, account.id())
        .await
        .expect("the lock is released on commit");
}

#[sqlx::test(migrations = "../../migrations")]
async fn balance_of_an_unknown_account_is_an_error_not_a_zero(pool: PgPool) {
    // Zero is a real balance. An unknown account must not be reported as one.
    assert!(PgLedgerRepository::new(pool)
        .balance(LedgerAccountId::generate())
        .await
        .is_err());
}

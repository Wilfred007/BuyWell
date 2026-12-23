//! Tests for the three Stellar Postgres adapters, against a real database.

use chrono::{DateTime, Duration, Utc};
use kudicall_common::{Currency, LedgerTransactionId, Money, UserId};
use kudicall_domain::wallet::entity::{FundingIntent, StellarObservedPayment};
use kudicall_domain::wallet::port::{
    MemoClaim, ObservationClaim, ObservationStatus, StellarFundingIntents,
    StellarObservedPaymentStore, StellarWatcherCursorStore,
};
use kudicall_domain::wallet::service::stellar_deposit::{
    DepositCredit, DepositDecision, RejectReason, ReviewReason, UnmatchedReason,
};
use kudicall_domain::wallet::value_object::{
    StellarAddress, StellarAsset, StellarMemo, StellarTxHash,
};
use rust_decimal::{dec, Decimal};
use sqlx::PgPool;
use uuid::Uuid;

use super::{PgStellarFundingIntents, PgStellarObservedPaymentStore, PgStellarWatcherCursorStore};

const PLATFORM: &str = "GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN7";
const OTHER: &str = "GBRPYHIL2CI3FNQ4BXLFMNDLFJUNPU2HY3ZMFSHONUCEOASW7QC7OX2H";
const ISSUER: &str = "GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN";
const HASH: &str = "3389e9f0f1a65f19736cacf544c2e825313e8447f569233bb8db39aa607c8889";
const GATEWAY_USD: &str = "00000000-0000-4000-8000-000000000007";

fn addr(s: &str) -> StellarAddress {
    StellarAddress::parse(s).unwrap()
}

fn t0() -> DateTime<Utc> {
    DateTime::from_timestamp(1_786_000_000, 0).unwrap()
}

fn usd(amount: Decimal) -> Money {
    Money::new(amount, Currency::Usd).unwrap()
}

async fn insert_user(pool: &PgPool) -> UserId {
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, phone_number) VALUES ($1, $2)")
        .bind(id)
        .bind(format!("+234{:010}", id.as_u128() % 1_000_000_000))
        .execute(pool)
        .await
        .expect("insert user");
    UserId::from_uuid(id)
}

fn intent(user: UserId, reference: &str) -> FundingIntent {
    FundingIntent::open(reference, user, usd(dec!(50)), t0(), Duration::hours(24)).unwrap()
}

fn payment(op_index: u32, asset: StellarAsset, memo: StellarMemo) -> StellarObservedPayment {
    StellarObservedPayment::new(
        StellarTxHash::parse(HASH).unwrap(),
        op_index,
        "9999",
        addr(OTHER),
        addr(PLATFORM),
        asset,
        dec!(50.1234567),
        memo,
        t0(),
        true,
    )
    .unwrap()
}

fn usdc() -> StellarAsset {
    StellarAsset::credit("USDC", addr(ISSUER)).unwrap()
}

/// A posted, balanced USD funding between the USD gateway and a fresh wallet, so a
/// credited observation has a real ledger transaction to point at.
async fn ledger_transaction(pool: &PgPool, user: UserId) -> LedgerTransactionId {
    let wallet = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO ledger_accounts (id, kind, owner_user_id, currency)
         VALUES ($1, 'user_wallet'::ledger_account_kind, $2, 'USD')",
    )
    .bind(wallet)
    .bind(user.as_uuid())
    .execute(pool)
    .await
    .expect("wallet account");
    sqlx::query("INSERT INTO ledger_balance_snapshots (account_id) VALUES ($1)")
        .bind(wallet)
        .execute(pool)
        .await
        .expect("snapshot");

    let id = Uuid::new_v4();
    let mut tx = pool.begin().await.expect("begin");
    sqlx::query(
        "INSERT INTO ledger_transactions (id, kind, status, currency, initiated_via, description)
         VALUES ($1, 'funding'::ledger_tx_kind, 'pending'::ledger_tx_status, 'USD',
                 'webhook'::initiated_via, 'wallet funding via stellar')",
    )
    .bind(id)
    .execute(&mut *tx)
    .await
    .expect("transaction");
    for (account, direction) in [
        (Uuid::parse_str(GATEWAY_USD).unwrap(), "debit"),
        (wallet, "credit"),
    ] {
        sqlx::query(
            "INSERT INTO ledger_entries (id, transaction_id, account_id, direction, amount)
             VALUES ($1, $2, $3, $4::entry_direction, 50)",
        )
        .bind(Uuid::new_v4())
        .bind(id)
        .bind(account)
        .bind(direction)
        .execute(&mut *tx)
        .await
        .expect("entry");
    }
    tx.commit().await.expect("balanced, so it commits");
    LedgerTransactionId::from_uuid(id)
}

// ── cursor ────────────────────────────────────────────────────────────────

#[sqlx::test(migrations = "../../migrations")]
async fn a_fresh_account_has_no_cursor_and_a_saved_one_is_read_back(pool: PgPool) {
    let cursors = PgStellarWatcherCursorStore::new(pool);

    assert_eq!(cursors.load(&addr(PLATFORM)).await.unwrap(), None);

    cursors.save(&addr(PLATFORM), "100").await.unwrap();
    assert_eq!(
        cursors.load(&addr(PLATFORM)).await.unwrap().as_deref(),
        Some("100")
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn saving_again_moves_the_cursor_and_does_not_add_a_row(pool: PgPool) {
    let cursors = PgStellarWatcherCursorStore::new(pool.clone());

    cursors.save(&addr(PLATFORM), "100").await.unwrap();
    cursors.save(&addr(PLATFORM), "250").await.unwrap();

    assert_eq!(
        cursors.load(&addr(PLATFORM)).await.unwrap().as_deref(),
        Some("250")
    );
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM stellar_watcher_cursors")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rows, 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn each_account_keeps_its_own_cursor(pool: PgPool) {
    let cursors = PgStellarWatcherCursorStore::new(pool);

    cursors.save(&addr(PLATFORM), "100").await.unwrap();

    assert_eq!(
        cursors.load(&addr(OTHER)).await.unwrap(),
        None,
        "a rotated address must start from the beginning, not inherit"
    );
}

// ── funding intents ───────────────────────────────────────────────────────

#[sqlx::test(migrations = "../../migrations")]
async fn an_intent_is_found_again_by_its_memo(pool: PgPool) {
    let user = insert_user(&pool).await;
    let intents = PgStellarFundingIntents::new(pool);

    let claim = intents.create(&intent(user, "kc_a"), 4242).await.unwrap();
    let found = intents.find_by_memo(4242).await.unwrap().expect("found");

    assert_eq!(claim, MemoClaim::Created);
    assert_eq!(found.reference(), "kc_a");
    assert_eq!(found.user_id(), user);
    assert_eq!(found.amount(), usd(dec!(50)));
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_unknown_memo_finds_nothing(pool: PgPool) {
    let intents = PgStellarFundingIntents::new(pool);
    assert!(intents.find_by_memo(7).await.unwrap().is_none());
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_taken_memo_is_reported_not_raised_and_nothing_is_written(pool: PgPool) {
    let user = insert_user(&pool).await;
    let intents = PgStellarFundingIntents::new(pool.clone());
    intents.create(&intent(user, "kc_a"), 4242).await.unwrap();

    let second = intents.create(&intent(user, "kc_b"), 4242).await.unwrap();

    assert_eq!(second, MemoClaim::MemoTaken);
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM funding_intents")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rows, 1, "the loser left no row behind");
    assert_eq!(
        intents
            .find_by_memo(4242)
            .await
            .unwrap()
            .unwrap()
            .reference(),
        "kc_a",
        "the memo still names the first intent"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_duplicate_reference_is_an_error_not_a_taken_memo(pool: PgPool) {
    // Otherwise a bug in reference generation would loop forever re-rolling memos.
    let user = insert_user(&pool).await;
    let intents = PgStellarFundingIntents::new(pool);
    intents.create(&intent(user, "kc_a"), 1).await.unwrap();

    let result = intents.create(&intent(user, "kc_a"), 2).await;

    assert!(result.is_err(), "{result:?}");
}

// ── observed payments ─────────────────────────────────────────────────────

#[sqlx::test(migrations = "../../migrations")]
async fn an_unmatched_payment_is_recorded_and_found_again_with_every_field(pool: PgPool) {
    let observations = PgStellarObservedPaymentStore::new(pool.clone());
    let p = payment(0, usdc(), StellarMemo::Id(999));
    let decision = DepositDecision::Unmatched {
        reason: UnmatchedReason::UnknownMemo,
    };

    let claim = observations.record(&p, &decision, None).await.unwrap();
    let found = observations
        .find(p.tx_hash(), 0)
        .await
        .unwrap()
        .expect("recorded");

    assert_eq!(claim, ObservationClaim::New);
    assert_eq!(found.status, ObservationStatus::Unmatched);
    assert_eq!(found.ledger_transaction_id, None);

    // The row holds what Horizon said, to Stellar's seven places.
    let (amount, asset, issuer, memo_type, memo, reason): (
        Decimal,
        String,
        Option<String>,
        String,
        Option<String>,
        Option<String>,
    ) = sqlx::query_as(
        "SELECT amount, asset_code, asset_issuer, memo_type, memo, reason
         FROM stellar_observed_payments",
    )
    .fetch_one(&pool)
    .await
    .unwrap();
    assert_eq!(amount, dec!(50.1234567));
    assert_eq!(asset, "USDC");
    assert_eq!(issuer.as_deref(), Some(ISSUER));
    assert_eq!(memo_type, "id");
    assert_eq!(memo.as_deref(), Some("999"));
    assert_eq!(reason.as_deref(), Some("no funding intent for this memo"));
}

#[sqlx::test(migrations = "../../migrations")]
async fn recording_the_same_operation_twice_is_a_no_op_the_second_time(pool: PgPool) {
    let observations = PgStellarObservedPaymentStore::new(pool.clone());
    let p = payment(0, usdc(), StellarMemo::None);
    let decision = DepositDecision::Unmatched {
        reason: UnmatchedReason::NoMemo,
    };

    let first = observations.record(&p, &decision, None).await.unwrap();
    let second = observations.record(&p, &decision, None).await.unwrap();

    assert_eq!(first, ObservationClaim::New);
    assert_eq!(second, ObservationClaim::AlreadyRecorded);
    let rows: i64 = sqlx::query_scalar("SELECT count(*) FROM stellar_observed_payments")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(rows, 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn two_operations_in_one_transaction_are_two_rows(pool: PgPool) {
    let observations = PgStellarObservedPaymentStore::new(pool);
    let decision = DepositDecision::Rejected {
        reason: RejectReason::UnacceptedAsset,
    };

    for op in 0..2 {
        let claim = observations
            .record(
                &payment(op, StellarAsset::Native, StellarMemo::None),
                &decision,
                None,
            )
            .await
            .unwrap();
        assert_eq!(claim, ObservationClaim::New, "op {op}");
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn lumens_are_stored_as_native_with_no_issuer(pool: PgPool) {
    let observations = PgStellarObservedPaymentStore::new(pool.clone());
    let p = payment(0, StellarAsset::Native, StellarMemo::None);
    let decision = DepositDecision::Rejected {
        reason: RejectReason::UnacceptedAsset,
    };

    observations.record(&p, &decision, None).await.unwrap();

    let (code, issuer): (String, Option<String>) =
        sqlx::query_as("SELECT asset_code, asset_issuer FROM stellar_observed_payments")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!((code.as_str(), issuer), ("native", None));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_credit_is_recorded_with_its_intent_and_ledger_transaction(pool: PgPool) {
    let user = insert_user(&pool).await;
    PgStellarFundingIntents::new(pool.clone())
        .create(&intent(user, "kc_a"), 4242)
        .await
        .unwrap();
    let ledger_id = ledger_transaction(&pool, user).await;
    let observations = PgStellarObservedPaymentStore::new(pool.clone());
    let p = payment(0, usdc(), StellarMemo::Id(4242));
    let decision = DepositDecision::Credit(DepositCredit {
        funding_reference: "kc_a".to_string(),
        user_id: user,
        amount: usd(dec!(50.1234)),
        dust: dec!(0.0000567),
        fulfils_intent: true,
    });

    observations
        .record(&p, &decision, Some(ledger_id))
        .await
        .unwrap();
    let found = observations.find(p.tx_hash(), 0).await.unwrap().unwrap();

    assert_eq!(found.status, ObservationStatus::Credited);
    assert_eq!(found.ledger_transaction_id, Some(ledger_id));
    let reference: Option<String> =
        sqlx::query_scalar("SELECT funding_reference FROM stellar_observed_payments")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(reference.as_deref(), Some("kc_a"));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_held_payment_keeps_the_intent_it_matched(pool: PgPool) {
    let user = insert_user(&pool).await;
    PgStellarFundingIntents::new(pool.clone())
        .create(&intent(user, "kc_a"), 4242)
        .await
        .unwrap();
    let observations = PgStellarObservedPaymentStore::new(pool.clone());
    let decision = DepositDecision::PendingReview {
        funding_reference: "kc_a".to_string(),
        reason: ReviewReason::ExpiredIntent,
    };

    observations
        .record(&payment(0, usdc(), StellarMemo::Id(4242)), &decision, None)
        .await
        .unwrap();

    let reference: Option<String> =
        sqlx::query_scalar("SELECT funding_reference FROM stellar_observed_payments")
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(
        reference.as_deref(),
        Some("kc_a"),
        "so an operator can find its intent"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_operation_never_recorded_is_not_found(pool: PgPool) {
    let observations = PgStellarObservedPaymentStore::new(pool);
    let hash = StellarTxHash::parse(HASH).unwrap();
    assert!(observations.find(&hash, 0).await.unwrap().is_none());
}

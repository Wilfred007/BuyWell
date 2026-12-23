//! Constraint tests for the Stellar rail's schema (migrations `20261223000001`
//! … `20261223000005`).
//!
//! Like `schema_tests`, these run against a real database and use runtime
//! `sqlx::query` so they stay out of the `.sqlx` cache: no adapter exists yet
//! to type-check against.

use sqlx::PgPool;
use uuid::Uuid;

const PAYMENT_GATEWAY_USD: &str = "00000000-0000-4000-8000-000000000007";

/// A syntactically valid Stellar account id (`G` + 55 base32 characters).
const ACCOUNT: &str = "GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN7";
const OTHER_ACCOUNT: &str = "GBRPYHIL2CI3FNQ4BXLFMNDLFJUNPU2HY3ZMFSHONUCEOASW7QC7OX2H";
const USDC_ISSUER: &str = "GA5ZSEJYB37JRC5AVCIA5MOP4RHTM335X2KGX3IHOJAPP5RE34K4KZVN";
const TX_HASH: &str = "3389e9f0f1a65f19736cacf544c2e825313e8447f569233bb8db39aa607c8889";

fn sqlstate(error: sqlx::Error) -> String {
    error
        .as_database_error()
        .and_then(|db| db.code())
        .map(|code| code.into_owned())
        .expect("expected a database error carrying a SQLSTATE")
}

async fn insert_user(pool: &PgPool) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query("INSERT INTO users (id, phone_number) VALUES ($1, $2)")
        .bind(id)
        .bind(format!("+234{:010}", id.as_u128() % 1_000_000_000))
        .execute(pool)
        .await
        .expect("insert user");
    id
}

async fn insert_intent(
    pool: &PgPool,
    user: Uuid,
    reference: &str,
    memo: Option<i64>,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO funding_intents (reference, user_id, amount, currency, expires_at, stellar_memo)
         VALUES ($1, $2, 50, 'USD', now() + interval '1 day', $3)",
    )
    .bind(reference)
    .bind(user)
    .bind(memo)
    .execute(pool)
    .await
    .map(|_| ())
}

/// An observation row with every column spelled out, so each test overrides
/// only the one it is about.
struct Observation {
    tx_hash: &'static str,
    op_index: i32,
    asset_code: &'static str,
    asset_issuer: Option<&'static str>,
    memo_type: &'static str,
    status: &'static str,
    reason: Option<&'static str>,
    funding_reference: Option<String>,
    ledger_transaction_id: Option<Uuid>,
}

impl Default for Observation {
    fn default() -> Self {
        Self {
            tx_hash: TX_HASH,
            op_index: 0,
            asset_code: "USDC",
            asset_issuer: Some(USDC_ISSUER),
            memo_type: "id",
            status: "unmatched",
            reason: Some("no funding intent for this memo"),
            funding_reference: None,
            ledger_transaction_id: None,
        }
    }
}

async fn insert_observation(pool: &PgPool, o: Observation) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO stellar_observed_payments
             (id, tx_hash, op_index, paging_token, source_account, destination_account,
              asset_code, asset_issuer, amount, memo_type, memo, ledger_closed_at,
              status, reason, funding_reference, ledger_transaction_id)
         VALUES ($1, $2, $3, '1', $4, $5, $6, $7, 50.1234567, $8, '42', now(),
                 $9, $10, $11, $12)",
    )
    .bind(Uuid::new_v4())
    .bind(o.tx_hash)
    .bind(o.op_index)
    .bind(OTHER_ACCOUNT)
    .bind(ACCOUNT)
    .bind(o.asset_code)
    .bind(o.asset_issuer)
    .bind(o.memo_type)
    .bind(o.status)
    .bind(o.reason)
    .bind(o.funding_reference)
    .bind(o.ledger_transaction_id)
    .execute(pool)
    .await
    .map(|_| ())
}

#[sqlx::test(migrations = "../../migrations")]
async fn stellar_is_an_accepted_provider(pool: PgPool) {
    sqlx::query(
        "INSERT INTO webhook_events (id, provider, reference, event_type, payload, signature_ok)
         VALUES ($1, 'stellar', 'txhash:0', 'payment', '{}'::jsonb, TRUE)",
    )
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await
    .expect("webhook_events admits stellar");

    sqlx::query(
        "INSERT INTO reconciliation_issues (id, provider, provider_reference, kind, severity)
         VALUES ($1, 'stellar', 'txhash:0', 'missing_from_ledger', 'critical')",
    )
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await
    .expect("reconciliation_issues admits stellar");
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_unknown_provider_is_still_refused(pool: PgPool) {
    let error = sqlx::query(
        "INSERT INTO webhook_events (id, provider, reference, event_type, payload, signature_ok)
         VALUES ($1, 'flutterwave', 'ref', 'charge', '{}'::jsonb, TRUE)",
    )
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await
    .expect_err("widening the CHECK must not remove it");

    assert_eq!(sqlstate(error), "23514");
}

#[sqlx::test(migrations = "../../migrations")]
async fn usd_platform_accounts_are_seeded_with_a_zero_snapshot(pool: PgPool) {
    let gateway: Uuid = PAYMENT_GATEWAY_USD.parse().expect("valid uuid");
    let (kind, currency): (String, String) =
        sqlx::query_as("SELECT kind::text, currency FROM ledger_accounts WHERE id = $1")
            .bind(gateway)
            .fetch_one(&pool)
            .await
            .expect("USD gateway account exists");
    assert_eq!(
        (kind.as_str(), currency.as_str()),
        ("payment_gateway", "USD")
    );

    let (balance, seq): (rust_decimal::Decimal, i64) = sqlx::query_as(
        "SELECT balance, last_entry_seq FROM ledger_balance_snapshots WHERE account_id = $1",
    )
    .bind(gateway)
    .fetch_one(&pool)
    .await
    .expect("USD gateway snapshot exists");
    assert_eq!((balance, seq), (rust_decimal::Decimal::ZERO, 0));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_stellar_memo_identifies_exactly_one_intent(pool: PgPool) {
    let user = insert_user(&pool).await;
    insert_intent(&pool, user, "kc_a", Some(1234))
        .await
        .expect("first intent with the memo");

    let error = insert_intent(&pool, user, "kc_b", Some(1234))
        .await
        .expect_err("a memo shared by two intents would credit the wrong one");
    assert_eq!(sqlstate(error), "23505");
}

#[sqlx::test(migrations = "../../migrations")]
async fn intents_without_a_memo_do_not_collide(pool: PgPool) {
    let user = insert_user(&pool).await;
    insert_intent(&pool, user, "kc_a", None)
        .await
        .expect("first");
    insert_intent(&pool, user, "kc_b", None)
        .await
        .expect("NULL memos are distinct: every non-Stellar intent has one");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_stellar_memo_must_be_positive(pool: PgPool) {
    let user = insert_user(&pool).await;
    for memo in [0_i64, -5] {
        let error = insert_intent(&pool, user, "kc_a", Some(memo))
            .await
            .expect_err("a non-positive memo is refused");
        assert_eq!(sqlstate(error), "23514", "memo {memo}");
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_cursor_is_per_account_and_only_accepts_stellar_addresses(pool: PgPool) {
    for (account, token) in [(ACCOUNT, "100"), (OTHER_ACCOUNT, "200")] {
        sqlx::query("INSERT INTO stellar_watcher_cursors (account, paging_token) VALUES ($1, $2)")
            .bind(account)
            .bind(token)
            .execute(&pool)
            .await
            .expect("each account keeps its own cursor");
    }

    let error = sqlx::query("INSERT INTO stellar_watcher_cursors (account, paging_token) VALUES ('not-an-address', '1')")
        .execute(&pool)
        .await
        .expect_err("a malformed address is refused");
    assert_eq!(sqlstate(error), "23514");

    let error =
        sqlx::query("INSERT INTO stellar_watcher_cursors (account, paging_token) VALUES ($1, '')")
            .bind("GAAZI4TCR3TY5OJHCTJC2A4QSY6CJWJH5IAJTGKIN2ER7LBNVKOCCWN6")
            .execute(&pool)
            .await
            .expect_err("an empty cursor would restart from the beginning silently");
    assert_eq!(sqlstate(error), "23514");
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_unmatched_payment_is_recorded_with_its_reason(pool: PgPool) {
    insert_observation(&pool, Observation::default())
        .await
        .expect("an unmatched deposit is a row, not a silent drop");
}

#[sqlx::test(migrations = "../../migrations")]
async fn one_operation_is_recorded_once_but_a_transaction_may_carry_several(pool: PgPool) {
    insert_observation(&pool, Observation::default())
        .await
        .expect("op 0");

    let error = insert_observation(&pool, Observation::default())
        .await
        .expect_err("the same operation seen twice is a replay");
    assert_eq!(sqlstate(error), "23505");

    insert_observation(
        &pool,
        Observation {
            op_index: 1,
            ..Observation::default()
        },
    )
    .await
    .expect("a second operation in the same transaction is a different payment");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_credit_needs_a_ledger_transaction_and_an_intent(pool: PgPool) {
    let error = insert_observation(
        &pool,
        Observation {
            status: "credited",
            reason: None,
            ..Observation::default()
        },
    )
    .await
    .expect_err("a credit with no ledger entry would be money we claim to have moved");
    assert_eq!(sqlstate(error), "23514");
}

#[sqlx::test(migrations = "../../migrations")]
async fn anything_not_credited_must_say_why(pool: PgPool) {
    let error = insert_observation(
        &pool,
        Observation {
            status: "rejected",
            reason: None,
            ..Observation::default()
        },
    )
    .await
    .expect_err("an unexplained rejection cannot be acted on by an operator");
    assert_eq!(sqlstate(error), "23514");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_non_native_asset_must_name_its_issuer(pool: PgPool) {
    let error = insert_observation(
        &pool,
        Observation {
            asset_issuer: None,
            ..Observation::default()
        },
    )
    .await
    .expect_err("a token called USDC with no issuer proves nothing");
    assert_eq!(sqlstate(error), "23514");

    insert_observation(
        &pool,
        Observation {
            asset_code: "native",
            asset_issuer: None,
            status: "rejected",
            reason: Some("XLM is not an accepted deposit asset"),
            ..Observation::default()
        },
    )
    .await
    .expect("native XLM has no issuer");

    let error = insert_observation(
        &pool,
        Observation {
            op_index: 2,
            asset_code: "native",
            asset_issuer: Some(USDC_ISSUER),
            status: "rejected",
            reason: Some("x"),
            ..Observation::default()
        },
    )
    .await
    .expect_err("native has no issuer to name");
    assert_eq!(sqlstate(error), "23514");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_transaction_hash_must_be_64_lowercase_hex_characters(pool: PgPool) {
    let error = insert_observation(
        &pool,
        Observation {
            tx_hash: "NOT-A-HASH",
            ..Observation::default()
        },
    )
    .await
    .expect_err("a malformed hash cannot be looked up on Horizon later");
    assert_eq!(sqlstate(error), "23514");
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_outbox_accepts_every_kind_the_domain_defines(pool: PgPool) {
    // The guard for a whole class of bug: a new `OutboxMessageKind` that the table's
    // CHECK does not allow is rejected only when the first real message is written, which
    // for a withdrawal is after the user's money has been reserved.
    for kind in kudicall_domain::wallet::port::OutboxMessageKind::ALL {
        sqlx::query(
            "INSERT INTO outbox (id, kind, payload, status, next_attempt_at, created_at)
             VALUES ($1, $2, '{}'::jsonb, 'pending', now(), now())",
        )
        .bind(Uuid::new_v4())
        .bind(kind.as_str())
        .execute(&pool)
        .await
        .unwrap_or_else(|error| panic!("the outbox refused kind `{}`: {error}", kind.as_str()));
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_outbox_still_refuses_a_kind_nobody_defined(pool: PgPool) {
    let error = sqlx::query(
        "INSERT INTO outbox (id, kind, payload, status, next_attempt_at, created_at)
         VALUES ($1, 'wire_transfer', '{}'::jsonb, 'pending', now(), now())",
    )
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await
    .expect_err("widening the CHECK must not remove it");

    assert_eq!(sqlstate(error), "23514");
}

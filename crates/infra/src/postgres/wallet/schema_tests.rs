//! Constraint tests for the money schema (P5-03 … P5-11).
//!
//! These run against a real database — `#[sqlx::test]` creates one per test,
//! applies every migration, and drops it afterwards. They are deliberately
//! written with runtime `sqlx::query` rather than the `query!` macros: there is
//! no adapter here to type-check against, and keeping them out of the `.sqlx`
//! cache means the cache still describes only shipped queries.
//!
//! The enum columns need explicit `::type` casts on their binds. That is the
//! one ergonomic cost of native Postgres enums over `TEXT` + `CHECK`, paid here
//! so the money tables get real types.

use sqlx::PgPool;
use uuid::Uuid;

/// Seeded platform accounts (migration `20260809000008`).
const SETTLEMENT_BANK_NGN: &str = "00000000-0000-4000-8000-000000000004";
const PAYMENT_GATEWAY_NGN: &str = "00000000-0000-4000-8000-000000000003";

/// SQLSTATE of a failed statement. Panics if the failure was not a database
/// error — a test that expected a constraint to fire and got a connection
/// error must not pass quietly.
fn sqlstate(error: sqlx::Error) -> String {
    error
        .as_database_error()
        .and_then(|db| db.code())
        .map(|code| code.into_owned())
        .expect("expected a database error carrying a SQLSTATE")
}

fn account(id: &str) -> Uuid {
    Uuid::parse_str(id).expect("seeded account id is a valid UUID")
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

/// A user wallet plus its zero snapshot — the shape every money write assumes.
async fn insert_wallet(pool: &PgPool, owner: Uuid) -> Uuid {
    let id = Uuid::new_v4();
    sqlx::query(
        "INSERT INTO ledger_accounts (id, kind, owner_user_id, currency)
         VALUES ($1, 'user_wallet'::ledger_account_kind, $2, 'NGN')",
    )
    .bind(id)
    .bind(owner)
    .execute(pool)
    .await
    .expect("insert wallet account");

    sqlx::query("INSERT INTO ledger_balance_snapshots (account_id) VALUES ($1)")
        .bind(id)
        .execute(pool)
        .await
        .expect("insert wallet snapshot");

    id
}

/// Open a transaction, insert a transaction row and two legs with the given
/// amounts, and try to commit. Returns whatever the commit did.
async fn commit_two_leg_transaction(
    pool: &PgPool,
    tx_id: Uuid,
    debit_account: Uuid,
    debit_amount: &str,
    credit_account: Uuid,
    credit_amount: &str,
) -> Result<(), sqlx::Error> {
    let mut tx = pool.begin().await?;

    sqlx::query(
        "INSERT INTO ledger_transactions (id, kind, status, currency, initiated_via, description)
         VALUES ($1, 'transfer'::ledger_tx_kind, 'pending'::ledger_tx_status, 'NGN',
                 'api'::initiated_via, 'schema test')",
    )
    .bind(tx_id)
    .execute(&mut *tx)
    .await?;

    for (account_id, direction, amount) in [
        (debit_account, "debit", debit_amount),
        (credit_account, "credit", credit_amount),
    ] {
        sqlx::query(
            "INSERT INTO ledger_entries (id, transaction_id, account_id, direction, amount)
             VALUES ($1, $2, $3, $4::entry_direction, $5::numeric)",
        )
        .bind(Uuid::new_v4())
        .bind(tx_id)
        .bind(account_id)
        .bind(direction)
        .bind(amount)
        .execute(&mut *tx)
        .await?;
    }

    tx.commit().await
}

async fn transaction_count(pool: &PgPool, tx_id: Uuid) -> i64 {
    sqlx::query_scalar::<_, i64>("SELECT count(*) FROM ledger_transactions WHERE id = $1")
        .bind(tx_id)
        .fetch_one(pool)
        .await
        .expect("count transactions")
}

#[sqlx::test(migrations = "../../migrations")]
async fn unbalanced_transaction_cannot_commit(pool: PgPool) {
    let user = insert_user(&pool).await;
    let wallet = insert_wallet(&pool, user).await;
    let tx_id = Uuid::new_v4();

    let result = commit_two_leg_transaction(
        &pool,
        tx_id,
        wallet,
        "100.0000",
        account(SETTLEMENT_BANK_NGN),
        "99.0000",
    )
    .await;

    assert_eq!(
        sqlstate(result.expect_err("an unbalanced transaction must not commit")),
        "23514",
        "expected a check violation from the balancing trigger"
    );
    assert_eq!(
        transaction_count(&pool, tx_id).await,
        0,
        "the rejected transaction must leave no trace"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn balanced_transaction_commits(pool: PgPool) {
    let user = insert_user(&pool).await;
    let wallet = insert_wallet(&pool, user).await;
    let tx_id = Uuid::new_v4();

    commit_two_leg_transaction(
        &pool,
        tx_id,
        wallet,
        "100.0000",
        account(SETTLEMENT_BANK_NGN),
        "100.0000",
    )
    .await
    .expect("a balanced transaction must commit");

    // Proves the trigger is deferred rather than absent: the first leg was
    // inserted alone and only the pair at COMMIT was ever balanced.
    assert_eq!(transaction_count(&pool, tx_id).await, 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn single_entry_transaction_cannot_commit(pool: PgPool) {
    let user = insert_user(&pool).await;
    let wallet = insert_wallet(&pool, user).await;
    let tx_id = Uuid::new_v4();

    let mut tx = pool.begin().await.expect("begin");
    sqlx::query(
        "INSERT INTO ledger_transactions (id, kind, status, currency, initiated_via, description)
         VALUES ($1, 'adjustment'::ledger_tx_kind, 'pending'::ledger_tx_status, 'NGN',
                 'admin'::initiated_via, 'one leg')",
    )
    .bind(tx_id)
    .execute(&mut *tx)
    .await
    .expect("insert transaction");
    sqlx::query(
        "INSERT INTO ledger_entries (id, transaction_id, account_id, direction, amount)
         VALUES ($1, $2, $3, 'debit'::entry_direction, 50.0000)",
    )
    .bind(Uuid::new_v4())
    .bind(tx_id)
    .bind(wallet)
    .execute(&mut *tx)
    .await
    .expect("insert single entry");

    assert_eq!(
        sqlstate(tx.commit().await.expect_err("one leg is not double entry")),
        "23514"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn transaction_without_entries_cannot_commit(pool: PgPool) {
    let tx_id = Uuid::new_v4();

    let mut tx = pool.begin().await.expect("begin");
    sqlx::query(
        "INSERT INTO ledger_transactions (id, kind, status, currency, initiated_via, description)
         VALUES ($1, 'adjustment'::ledger_tx_kind, 'pending'::ledger_tx_status, 'NGN',
                 'admin'::initiated_via, 'no legs')",
    )
    .bind(tx_id)
    .execute(&mut *tx)
    .await
    .expect("insert transaction");

    // The balancing trigger never fires for an entry-less transaction; this is
    // the second trigger's job.
    assert_eq!(
        sqlstate(
            tx.commit()
                .await
                .expect_err("a transaction with no entries moved nothing")
        ),
        "23514"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn update_on_ledger_entries_does_nothing(pool: PgPool) {
    let user = insert_user(&pool).await;
    let wallet = insert_wallet(&pool, user).await;
    let tx_id = Uuid::new_v4();
    commit_two_leg_transaction(
        &pool,
        tx_id,
        wallet,
        "100.0000",
        account(SETTLEMENT_BANK_NGN),
        "100.0000",
    )
    .await
    .expect("commit");

    let affected = sqlx::query("UPDATE ledger_entries SET amount = 1 WHERE transaction_id = $1")
        .bind(tx_id)
        .execute(&pool)
        .await
        .expect("update runs without error")
        .rows_affected();

    // The rule swallows the write rather than raising. Code that needs to know
    // it failed has to check the row count — hence this assertion, not a
    // `expect_err`.
    assert_eq!(affected, 0, "the immutability rule must swallow the UPDATE");

    let amounts = sqlx::query_scalar::<_, String>(
        "SELECT amount::text FROM ledger_entries WHERE transaction_id = $1 ORDER BY seq",
    )
    .bind(tx_id)
    .fetch_all(&pool)
    .await
    .expect("read amounts");
    assert_eq!(
        amounts,
        vec!["100.0000".to_string(), "100.0000".to_string()]
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn delete_on_ledger_entries_does_nothing(pool: PgPool) {
    let user = insert_user(&pool).await;
    let wallet = insert_wallet(&pool, user).await;
    let tx_id = Uuid::new_v4();
    commit_two_leg_transaction(
        &pool,
        tx_id,
        wallet,
        "100.0000",
        account(SETTLEMENT_BANK_NGN),
        "100.0000",
    )
    .await
    .expect("commit");

    let affected = sqlx::query("DELETE FROM ledger_entries WHERE transaction_id = $1")
        .bind(tx_id)
        .execute(&pool)
        .await
        .expect("delete runs without error")
        .rows_affected();
    assert_eq!(affected, 0, "the immutability rule must swallow the DELETE");

    let remaining = sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM ledger_entries WHERE transaction_id = $1",
    )
    .bind(tx_id)
    .fetch_one(&pool)
    .await
    .expect("count entries");
    assert_eq!(remaining, 2, "both legs must still be there");
}

#[sqlx::test(migrations = "../../migrations")]
async fn duplicate_idempotency_key_is_rejected(pool: PgPool) {
    let user = insert_user(&pool).await;
    // A client-generated UUID v4, per the `IdempotencyKey` newtype.
    let key = Uuid::new_v4();

    for attempt in 0..2 {
        let result = sqlx::query(
            "INSERT INTO idempotency_keys
                 (id, user_id, idempotency_key, endpoint, request_fingerprint, status, expires_at)
             VALUES ($1, $2, $3, 'POST /v1/wallet/withdraw', 'fingerprint',
                     'in_progress'::idempotency_status, now() + interval '24 hours')",
        )
        .bind(Uuid::new_v4())
        .bind(user)
        .bind(key)
        .execute(&pool)
        .await;

        match attempt {
            0 => {
                result.expect("the first use of a key must be accepted");
            }
            _ => assert_eq!(
                sqlstate(result.expect_err("the second use of a key must be rejected")),
                "23505"
            ),
        }
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn second_ngn_wallet_for_one_user_is_rejected(pool: PgPool) {
    let user = insert_user(&pool).await;
    insert_wallet(&pool, user).await;

    let result = sqlx::query(
        "INSERT INTO ledger_accounts (id, kind, owner_user_id, currency)
         VALUES ($1, 'user_wallet'::ledger_account_kind, $2, 'NGN')",
    )
    .bind(Uuid::new_v4())
    .bind(user)
    .execute(&pool)
    .await;

    assert_eq!(
        sqlstate(result.expect_err("one wallet per user per currency")),
        "23505"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn second_platform_revenue_account_is_rejected(pool: PgPool) {
    let result = sqlx::query(
        "INSERT INTO ledger_accounts (id, kind, owner_user_id, currency)
         VALUES ($1, 'platform_revenue'::ledger_account_kind, NULL, 'NGN')",
    )
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await;

    assert_eq!(
        sqlstate(result.expect_err("platform accounts are singletons per kind and currency")),
        "23505"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn user_wallet_account_requires_an_owner(pool: PgPool) {
    let result = sqlx::query(
        "INSERT INTO ledger_accounts (id, kind, owner_user_id, currency)
         VALUES ($1, 'user_wallet'::ledger_account_kind, NULL, 'NGN')",
    )
    .bind(Uuid::new_v4())
    .execute(&pool)
    .await;

    assert_eq!(
        sqlstate(result.expect_err("a user wallet without an owner is not representable")),
        "23514"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn user_wallet_snapshot_cannot_go_negative(pool: PgPool) {
    let user = insert_user(&pool).await;
    let wallet = insert_wallet(&pool, user).await;

    let result =
        sqlx::query("UPDATE ledger_balance_snapshots SET balance = -1 WHERE account_id = $1")
            .bind(wallet)
            .execute(&pool)
            .await;

    assert_eq!(
        sqlstate(result.expect_err("a user wallet may not go negative")),
        "23514"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn gateway_snapshot_may_go_negative(pool: PgPool) {
    // The other half of the same rule: funds in transit are legitimately
    // negative on a gateway account, so the trigger must not fire here.
    let affected =
        sqlx::query("UPDATE ledger_balance_snapshots SET balance = -1 WHERE account_id = $1")
            .bind(account(PAYMENT_GATEWAY_NGN))
            .execute(&pool)
            .await
            .expect("a gateway account may go negative")
            .rows_affected();

    assert_eq!(affected, 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn platform_accounts_are_seeded(pool: PgPool) {
    // One account per kind per currency: the NGN set (`20260809000008`) and
    // the USD set (`20261223000002`).
    let accounts = sqlx::query_as::<_, (String, String)>(
        "SELECT currency, kind::text FROM ledger_accounts
         WHERE kind <> 'user_wallet' ORDER BY currency, kind::text",
    )
    .fetch_all(&pool)
    .await
    .expect("read seeded accounts");

    let expected: Vec<(String, String)> = ["NGN", "USD"]
        .into_iter()
        .flat_map(|currency| {
            [
                "escrow",
                "payment_gateway",
                "platform_revenue",
                "settlement_bank",
            ]
            .into_iter()
            .map(move |kind| (currency.to_string(), kind.to_string()))
        })
        .collect();
    assert_eq!(accounts, expected);

    let snapshots = sqlx::query_scalar::<_, i64>(
        "SELECT count(*) FROM ledger_balance_snapshots s
         JOIN ledger_accounts a ON a.id = s.account_id
         WHERE a.kind <> 'user_wallet' AND s.balance = 0 AND s.last_entry_seq = 0",
    )
    .fetch_one(&pool)
    .await
    .expect("count seeded snapshots");

    assert_eq!(
        snapshots, 8,
        "every platform account needs a zero snapshot to lock"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn entry_seq_is_monotonic(pool: PgPool) {
    let user = insert_user(&pool).await;
    let wallet = insert_wallet(&pool, user).await;

    for _ in 0..2 {
        commit_two_leg_transaction(
            &pool,
            Uuid::new_v4(),
            wallet,
            "10.0000",
            account(SETTLEMENT_BANK_NGN),
            "10.0000",
        )
        .await
        .expect("commit");
    }

    let sequences = sqlx::query_scalar::<_, i64>(
        "SELECT seq FROM ledger_entries WHERE account_id = $1 ORDER BY seq",
    )
    .bind(wallet)
    .fetch_all(&pool)
    .await
    .expect("read sequences");

    assert_eq!(sequences.len(), 2);
    assert!(
        sequences[0] < sequences[1],
        "seq must advance: {sequences:?}"
    );
}

//! Tests for the internal consistency checks (P9-06).
//!
//! Every violation these queries look for is something the schema's own
//! constraints, rules and triggers are supposed to make unreachable through
//! a normal write path. Proving the queries actually catch a violation
//! therefore means deliberately defeating the protection first — disabling
//! the trigger or rule that would otherwise refuse the bad row — the same
//! way `schema_tests.rs` proves a constraint fires by trying to break it.

use sqlx::PgPool;
use uuid::Uuid;

use super::consistency::{
    negative_protected_balances, run_consistency_check, snapshot_drift,
    unbalanced_posted_transactions,
};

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

/// A user wallet plus its zero snapshot.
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

/// The fixed-UUID platform accounts seeded by migration `20260809000008`,
/// already carrying a zero snapshot — inserting a second one of any kind
/// would collide with `ledger_accounts_one_platform_account_per_kind_currency`.
fn escrow_ngn() -> Uuid {
    Uuid::parse_str("00000000-0000-4000-8000-000000000001").unwrap()
}
fn settlement_bank_ngn() -> Uuid {
    Uuid::parse_str("00000000-0000-4000-8000-000000000004").unwrap()
}

/// Insert a transaction row and two legs directly, with the balancing
/// trigger switched off for the duration — the only way to get an unbalanced
/// pair (or a single-account transfer) past a schema built to refuse one.
async fn force_insert_unbalanced_posted_transaction(
    pool: &PgPool,
    tx_id: Uuid,
    debit_account: Uuid,
    debit_amount: &str,
    credit_account: Uuid,
    credit_amount: &str,
) {
    sqlx::query("ALTER TABLE ledger_entries DISABLE TRIGGER ledger_entries_balance")
        .execute(pool)
        .await
        .expect("disable the balancing trigger");

    // Both deferred triggers fire at COMMIT, so the row and its legs must
    // land in one transaction — three separate autocommits would let the
    // "has entries" trigger see the bare transaction row alone and reject it.
    let mut tx = pool.begin().await.expect("begin");

    sqlx::query(
        "INSERT INTO ledger_transactions
             (id, kind, status, currency, initiated_via, description, posted_at)
         VALUES ($1, 'transfer'::ledger_tx_kind, 'posted'::ledger_tx_status, 'NGN',
                 'api'::initiated_via, 'consistency test', now())",
    )
    .bind(tx_id)
    .execute(&mut *tx)
    .await
    .expect("insert transaction");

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
        .await
        .expect("insert leg");
    }

    tx.commit().await.expect("commit");

    sqlx::query("ALTER TABLE ledger_entries ENABLE TRIGGER ledger_entries_balance")
        .execute(pool)
        .await
        .expect("re-enable the balancing trigger");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_healthy_ledger_reports_nothing(pool: PgPool) {
    // Sanity check first: an empty ledger is not silently "everything is
    // wrong" or "the query is broken" — it is genuinely clean.
    assert!(unbalanced_posted_transactions(&pool)
        .await
        .unwrap()
        .is_empty());
    assert!(snapshot_drift(&pool).await.unwrap().is_empty());
    assert!(negative_protected_balances(&pool).await.unwrap().is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_unbalanced_posted_transaction_is_caught(pool: PgPool) {
    let user = insert_user(&pool).await;
    let wallet = insert_wallet(&pool, user).await;
    let settlement = settlement_bank_ngn();
    let tx_id = Uuid::new_v4();

    force_insert_unbalanced_posted_transaction(
        &pool, tx_id, wallet, "100.0000", settlement, "90.0000",
    )
    .await;

    let found = unbalanced_posted_transactions(&pool).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].transaction_id, tx_id);
    assert_eq!(
        found[0].imbalance,
        "10.0000".parse().unwrap(),
        "100 debited minus 90 credited"
    );

    // Real entries were inserted for both accounts, and neither snapshot was
    // touched — so both also legitimately drift from a recomputation. That is
    // a correct side effect of this fixture, not evidence about the balance
    // check; `a_drifted_snapshot_is_caught` proves that one on its own.
    assert_eq!(snapshot_drift(&pool).await.unwrap().len(), 2);
    assert!(negative_protected_balances(&pool).await.unwrap().is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_balanced_posted_transaction_is_not_flagged(pool: PgPool) {
    let user = insert_user(&pool).await;
    let wallet = insert_wallet(&pool, user).await;
    let settlement = settlement_bank_ngn();
    let tx_id = Uuid::new_v4();

    force_insert_unbalanced_posted_transaction(
        &pool, tx_id, wallet, "100.0000", settlement, "100.0000",
    )
    .await;

    assert!(unbalanced_posted_transactions(&pool)
        .await
        .unwrap()
        .is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_drifted_snapshot_is_caught(pool: PgPool) {
    let user = insert_user(&pool).await;
    let wallet = insert_wallet(&pool, user).await;

    // No entries were ever posted for this account, so `ledger_balance()`
    // computes zero. Corrupt only the cache, the way a bug in `apply` (or a
    // direct write that bypassed it) would.
    sqlx::query("UPDATE ledger_balance_snapshots SET balance = 500.0000 WHERE account_id = $1")
        .bind(wallet)
        .execute(&pool)
        .await
        .expect("corrupt the snapshot");

    let found = snapshot_drift(&pool).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].account_id, wallet);
    assert_eq!(found[0].snapshot_balance, "500.0000".parse().unwrap());
    assert_eq!(
        found[0].computed_balance,
        "0.0000".parse().unwrap(),
        "no entries were ever posted for this account"
    );

    assert!(unbalanced_posted_transactions(&pool)
        .await
        .unwrap()
        .is_empty());
    assert!(negative_protected_balances(&pool).await.unwrap().is_empty());
}

/// Corrupt `account_id`'s snapshot to a negative balance, bypassing the
/// trigger that exists specifically to refuse this.
async fn force_negative_snapshot(pool: &PgPool, account_id: Uuid) {
    sqlx::query(
        "ALTER TABLE ledger_balance_snapshots DISABLE TRIGGER ledger_balance_snapshots_non_negative",
    )
    .execute(pool)
    .await
    .expect("disable the non-negative trigger");

    sqlx::query("UPDATE ledger_balance_snapshots SET balance = -50.0000 WHERE account_id = $1")
        .bind(account_id)
        .execute(pool)
        .await
        .expect("force a negative balance");

    sqlx::query(
        "ALTER TABLE ledger_balance_snapshots ENABLE TRIGGER ledger_balance_snapshots_non_negative",
    )
    .execute(pool)
    .await
    .expect("re-enable the non-negative trigger");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_negative_user_wallet_is_caught(pool: PgPool) {
    let user = insert_user(&pool).await;
    let wallet = insert_wallet(&pool, user).await;
    force_negative_snapshot(&pool, wallet).await;

    let found = negative_protected_balances(&pool).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].account_id, wallet);
    assert_eq!(found[0].balance, "-50.0000".parse().unwrap());
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_negative_escrow_account_is_also_caught(pool: PgPool) {
    // Not just `user_wallet` — `LedgerAccountKind::may_go_negative` is false
    // for escrow too ("a negative balance means we released more than was
    // ever deposited"), and the DB's own trigger already protects both.
    let escrow = escrow_ngn();
    force_negative_snapshot(&pool, escrow).await;

    let found = negative_protected_balances(&pool).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].account_id, escrow);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_negative_settlement_account_is_not_flagged(pool: PgPool) {
    // The whole reason `may_go_negative` is `true` for the asset accounts:
    // a gateway or settlement account legitimately goes negative while funds
    // are in transit, and this check must not page on that.
    let settlement = settlement_bank_ngn();
    sqlx::query("UPDATE ledger_balance_snapshots SET balance = -50.0000 WHERE account_id = $1")
        .bind(settlement)
        .execute(&pool)
        .await
        .expect("settlement accounts have no non-negative trigger to defeat");

    assert!(negative_protected_balances(&pool).await.unwrap().is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_healthy_report_is_healthy(pool: PgPool) {
    let report = run_consistency_check(&pool).await.unwrap();
    assert!(report.is_healthy());
    assert_eq!(report.violation_count(), 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_report_aggregates_every_check_and_counts_every_violation(pool: PgPool) {
    let user = insert_user(&pool).await;
    let wallet = insert_wallet(&pool, user).await;

    // One drifted-but-positive snapshot, one drifted-and-negative wallet —
    // deliberately not touching the balancing check, so the report's count
    // is proven to be a sum across checks rather than one check's length
    // repeated three times. A negative wallet is *also* drift (its zero
    // entries compute to 0, not -50), so it counts in both buckets — that
    // is correct, not a double-count bug: they are different questions.
    sqlx::query("UPDATE ledger_balance_snapshots SET balance = 500.0000 WHERE account_id = $1")
        .bind(wallet)
        .execute(&pool)
        .await
        .expect("corrupt the snapshot");

    let user2 = insert_user(&pool).await;
    let wallet2 = insert_wallet(&pool, user2).await;
    force_negative_snapshot(&pool, wallet2).await;

    let report = run_consistency_check(&pool).await.unwrap();
    assert!(!report.is_healthy());
    assert_eq!(report.unbalanced_transactions.len(), 0);
    assert_eq!(
        report.drifted_snapshots.len(),
        2,
        "both corrupted snapshots disagree with a recomputation"
    );
    assert_eq!(report.negative_balances.len(), 1);
    assert_eq!(report.violation_count(), 3);
}

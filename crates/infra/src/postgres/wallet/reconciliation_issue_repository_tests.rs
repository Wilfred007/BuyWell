//! Tests for `PgReconciliationIssueRepository` (P9-04).

use chrono::{DateTime, Utc};
use kudicall_common::{Currency, LedgerTransactionId, Money, ReconciliationIssueId};
use kudicall_domain::wallet::entity::ReconciliationIssue;
use kudicall_domain::wallet::port::{PaymentProvider, ReconciliationIssueRepository};
use kudicall_domain::wallet::service::reconciliation::Mismatch;
use kudicall_domain::wallet::value_object::TransactionStatus;
use sqlx::PgPool;
use uuid::Uuid;

use super::PgReconciliationIssueRepository;

/// The fixed-UUID settlement platform account seeded by migration
/// `20260809000008` — used as the credit leg of a throwaway posted
/// transaction, the same fixture `consistency_tests.rs` uses.
fn settlement_bank_ngn() -> Uuid {
    Uuid::parse_str("00000000-0000-4000-8000-000000000004").unwrap()
}

fn naira(amount: rust_decimal::Decimal) -> Money {
    Money::new(amount, Currency::Ngn).expect("test fixture within scale")
}

fn now() -> DateTime<Utc> {
    DateTime::from_timestamp(1_786_000_000, 0).expect("a valid instant")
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

/// A real, balanced, `posted` ledger transaction — the legitimate FK target
/// for `ledger_transaction_id`.
async fn a_real_posted_transaction(pool: &PgPool) -> LedgerTransactionId {
    let user = insert_user(pool).await;
    let wallet = insert_wallet(pool, user).await;
    let tx_id = Uuid::new_v4();

    let mut tx = pool.begin().await.expect("begin");
    sqlx::query(
        "INSERT INTO ledger_transactions
             (id, kind, status, currency, initiated_via, description, posted_at)
         VALUES ($1, 'transfer'::ledger_tx_kind, 'posted'::ledger_tx_status, 'NGN',
                 'api'::initiated_via, 'reconciliation issue test', now())",
    )
    .bind(tx_id)
    .execute(&mut *tx)
    .await
    .expect("insert transaction");

    for (account_id, direction) in [(wallet, "debit"), (settlement_bank_ngn(), "credit")] {
        sqlx::query(
            "INSERT INTO ledger_entries (id, transaction_id, account_id, direction, amount)
             VALUES ($1, $2, $3, $4::entry_direction, 1000.0000)",
        )
        .bind(Uuid::new_v4())
        .bind(tx_id)
        .bind(account_id)
        .bind(direction)
        .execute(&mut *tx)
        .await
        .expect("insert leg");
    }
    tx.commit().await.expect("commit");

    LedgerTransactionId::from_uuid(tx_id)
}

/// The stored columns this test suite checks — read with plain `sqlx::query`
/// rather than the `query!` macro, the same reasoning as `schema_tests.rs`:
/// there is no second adapter here to type-check against.
struct StoredRow {
    provider: String,
    provider_reference: Option<String>,
    ledger_transaction_id: Option<Uuid>,
    kind: String,
    severity: String,
    details: serde_json::Value,
    resolved: bool,
}

async fn fetch(pool: &PgPool, id: Uuid) -> StoredRow {
    // `details::text` for the same reason the repository writes it as
    // `$N::text::jsonb`: no `query!` macro type-checking for JSONB without
    // sqlx's `json` feature, which nothing else in this crate needs yet.
    let row = sqlx::query!(
        r#"
        SELECT provider, provider_reference, ledger_transaction_id, kind,
               severity, details::text AS "details!", resolved
        FROM reconciliation_issues
        WHERE id = $1
        "#,
        id,
    )
    .fetch_one(pool)
    .await
    .expect("fetch the stored issue");

    StoredRow {
        provider: row.provider,
        provider_reference: row.provider_reference,
        ledger_transaction_id: row.ledger_transaction_id,
        kind: row.kind,
        severity: row.severity,
        details: serde_json::from_str(&row.details).expect("stored details is valid JSON"),
        resolved: row.resolved,
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn missing_from_ledger_stores_only_the_provider_reference(pool: PgPool) {
    let repo = PgReconciliationIssueRepository::new(pool.clone());
    let id = ReconciliationIssueId::generate();

    let issue = ReconciliationIssue::detected(
        id,
        PaymentProvider::Paystack,
        Some("T123456789".to_string()),
        None,
        Mismatch::MissingFromLedger,
        now(),
    );
    repo.record(&issue).await.expect("record");

    let stored = fetch(&pool, id.as_uuid()).await;
    assert_eq!(stored.provider, "paystack");
    assert_eq!(stored.provider_reference.as_deref(), Some("T123456789"));
    assert_eq!(stored.ledger_transaction_id, None);
    assert_eq!(stored.kind, "missing_from_ledger");
    assert_eq!(stored.severity, "critical");
    assert!(!stored.resolved, "an issue starts unresolved");
}

#[sqlx::test(migrations = "../../migrations")]
async fn missing_from_provider_stores_only_the_ledger_transaction(pool: PgPool) {
    let ledger_transaction_id = a_real_posted_transaction(&pool).await;
    let repo = PgReconciliationIssueRepository::new(pool.clone());
    let id = ReconciliationIssueId::generate();

    let issue = ReconciliationIssue::detected(
        id,
        PaymentProvider::Monnify,
        None,
        Some(ledger_transaction_id),
        Mismatch::MissingFromProvider,
        now(),
    );
    repo.record(&issue).await.expect("record");

    let stored = fetch(&pool, id.as_uuid()).await;
    assert_eq!(stored.provider, "monnify");
    assert_eq!(stored.provider_reference, None);
    assert_eq!(
        stored.ledger_transaction_id,
        Some(ledger_transaction_id.as_uuid())
    );
    assert_eq!(stored.kind, "missing_from_provider");
    assert_eq!(stored.severity, "critical");
}

#[sqlx::test(migrations = "../../migrations")]
async fn neither_side_known_is_refused_by_the_schema(pool: PgPool) {
    // The schema's own guard against a subject-less row must fire before
    // this ever reaches a human as an unexplained page — proven directly
    // rather than trusted, the same way `schema_tests.rs` proves every other
    // constraint by trying to break it.
    let repo = PgReconciliationIssueRepository::new(pool.clone());
    let issue = ReconciliationIssue::detected(
        ReconciliationIssueId::generate(),
        PaymentProvider::Monnify,
        None,
        None,
        Mismatch::StuckPending,
        now(),
    );

    assert!(repo.record(&issue).await.is_err());
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_amount_mismatch_records_both_amounts_in_details(pool: PgPool) {
    let repo = PgReconciliationIssueRepository::new(pool.clone());
    let id = ReconciliationIssueId::generate();

    let issue = ReconciliationIssue::detected(
        id,
        PaymentProvider::Paystack,
        Some("T987654321".to_string()),
        None,
        Mismatch::AmountMismatch {
            ledger: naira(rust_decimal::Decimal::new(100000, 2)),
            provider: naira(rust_decimal::Decimal::new(99000, 2)),
        },
        now(),
    );
    repo.record(&issue).await.expect("record");

    let stored = fetch(&pool, id.as_uuid()).await;
    assert_eq!(stored.kind, "amount_mismatch");
    assert_eq!(stored.severity, "critical");
    assert_eq!(stored.details["ledger_amount"], "1000.00");
    assert_eq!(stored.details["provider_amount"], "990.00");
    assert_eq!(stored.details["ledger_currency"], "NGN");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_status_mismatch_records_both_statuses_in_details(pool: PgPool) {
    let repo = PgReconciliationIssueRepository::new(pool.clone());
    let id = ReconciliationIssueId::generate();

    let issue = ReconciliationIssue::detected(
        id,
        PaymentProvider::Paystack,
        Some("T555".to_string()),
        None,
        Mismatch::StatusMismatch {
            ledger: TransactionStatus::Pending,
            provider: kudicall_domain::wallet::service::reconciliation::ProviderStatus::Settled,
        },
        now(),
    );
    repo.record(&issue).await.expect("record");

    let stored = fetch(&pool, id.as_uuid()).await;
    assert_eq!(stored.kind, "status_mismatch");
    assert_eq!(stored.severity, "medium");
    assert_eq!(stored.details["ledger_status"], "pending");
}

#[sqlx::test(migrations = "../../migrations")]
async fn two_issues_for_the_same_transaction_are_both_kept(pool: PgPool) {
    // Unlike `webhook_events` (one row per provider event, ever), a
    // transaction can legitimately accumulate more than one reconciliation
    // issue over time (e.g. flagged stuck, then later found with a
    // mismatched amount once the provider does answer) — there is no
    // uniqueness constraint here, deliberately.
    let ledger_transaction_id = a_real_posted_transaction(&pool).await;
    let repo = PgReconciliationIssueRepository::new(pool.clone());

    for mismatch in [Mismatch::MissingFromProvider, Mismatch::StuckPending] {
        let issue = ReconciliationIssue::detected(
            ReconciliationIssueId::generate(),
            PaymentProvider::Monnify,
            None,
            Some(ledger_transaction_id),
            mismatch,
            now(),
        );
        repo.record(&issue).await.expect("record");
    }

    let count = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM reconciliation_issues WHERE ledger_transaction_id = $1",
    )
    .bind(ledger_transaction_id.as_uuid())
    .fetch_one(&pool)
    .await
    .expect("count issues");
    assert_eq!(count, 2);
}

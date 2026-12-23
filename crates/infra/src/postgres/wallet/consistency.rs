//! Internal ledger consistency checks (P9-06).
//!
//! Three read-only queries, run against the real ledger rather than a fake.
//! Each states an invariant the schema is *supposed* to make unreachable
//! (the balancing constraint trigger, the immutability rule on
//! `ledger_entries`, the non-negative snapshot trigger) — this is the second
//! line of defence for the day one of those is weakened by a future
//! migration, bypassed by a direct `psql` intervention, or defeated by a bug
//! nothing else catches. Any row returned is a page, never a log line nobody
//! reads.
//!
//! Plain functions, not a repository behind a port: this is a reporting
//! query with no transaction boundary and no business orchestration, exactly
//! the carve-out the repository-pattern rule allows — wrapping a handful of read-only
//! SQL queries in a trait would buy nothing and cost `query!`'s compile-time
//! type checking.

use rust_decimal::Decimal;
use uuid::Uuid;

use sqlx::PgPool;

/// A `posted` transaction whose legs do not sum to zero.
///
/// Stated over the **raw** debit-positive/credit-negative quantity —
/// `Σdebits = Σcredits` is an accounting identity independent of any one
/// account's orientation, unlike [`SnapshotDrift`] below.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnbalancedTransaction {
    /// The offending transaction.
    pub transaction_id: Uuid,
    /// What it's off by. Non-zero by construction — the query filters for it.
    pub imbalance: Decimal,
}

/// Find every `posted` transaction whose entries do not balance.
///
/// # Errors
///
/// A connection or query failure. The caller (the hourly consistency job)
/// treats this the same as a found violation — see its own docs.
pub async fn unbalanced_posted_transactions(
    pool: &PgPool,
) -> Result<Vec<UnbalancedTransaction>, sqlx::Error> {
    sqlx::query_as!(
        UnbalancedTransaction,
        r#"
        SELECT
            t.id AS "transaction_id!",
            SUM(CASE WHEN e.direction = 'debit' THEN e.amount ELSE -e.amount END) AS "imbalance!"
        FROM ledger_transactions t
        JOIN ledger_entries e ON e.transaction_id = t.id
        WHERE t.status = 'posted'
        GROUP BY t.id
        HAVING SUM(CASE WHEN e.direction = 'debit' THEN e.amount ELSE -e.amount END) <> 0
        "#,
    )
    .fetch_all(pool)
    .await
}

/// An account whose cached snapshot disagrees with a fresh fold over its
/// entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotDrift {
    /// The drifted account.
    pub account_id: Uuid,
    /// What `ledger_balance_snapshots` currently says.
    pub snapshot_balance: Decimal,
    /// What folding `ledger_entries` says, right now (`ledger_balance()`,
    /// added by the `20260816000001` migration — the account-oriented
    /// convention, matching `LedgerAccount::signed_effect`, deliberately the
    /// opposite sign rule from [`UnbalancedTransaction`] above).
    pub computed_balance: Decimal,
}

/// Find every account whose snapshot has drifted from a recomputation.
///
/// # Errors
///
/// As [`unbalanced_posted_transactions`].
pub async fn snapshot_drift(pool: &PgPool) -> Result<Vec<SnapshotDrift>, sqlx::Error> {
    sqlx::query_as!(
        SnapshotDrift,
        r#"
        SELECT
            s.account_id AS "account_id!",
            s.balance AS "snapshot_balance!",
            ledger_balance(s.account_id) AS "computed_balance!"
        FROM ledger_balance_snapshots s
        WHERE s.balance <> ledger_balance(s.account_id)
        "#,
    )
    .fetch_all(pool)
    .await
}

/// An account that must never go negative — a user
/// spending money they do not have is the failure this whole subsystem
/// exists to prevent — but currently is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NegativeBalance {
    /// The offending account.
    pub account_id: Uuid,
    /// The negative balance it currently holds.
    pub balance: Decimal,
}

/// Find every `user_wallet` or `escrow` account holding a negative balance.
///
/// Both kinds, not just `user_wallet` — `LedgerAccountKind::may_go_negative`
/// (crates/domain) says `false` for both, and the DB's own
/// `assert_snapshot_non_negative` trigger already enforces exactly this
/// pair. Widened from the architecture reference's illustrative
/// `user_wallet`-only query to match the real invariant.
///
/// # Errors
///
/// As [`unbalanced_posted_transactions`].
pub async fn negative_protected_balances(
    pool: &PgPool,
) -> Result<Vec<NegativeBalance>, sqlx::Error> {
    sqlx::query_as!(
        NegativeBalance,
        r#"
        SELECT a.id AS "account_id!", s.balance AS "balance!"
        FROM ledger_balance_snapshots s
        JOIN ledger_accounts a ON a.id = s.account_id
        WHERE a.kind IN ('user_wallet', 'escrow') AND s.balance < 0
        "#,
    )
    .fetch_all(pool)
    .await
}

/// All three checks, run together. The unit the hourly job actually acts on.
#[derive(Debug, Clone, Default)]
pub struct ConsistencyReport {
    /// From [`unbalanced_posted_transactions`].
    pub unbalanced_transactions: Vec<UnbalancedTransaction>,
    /// From [`snapshot_drift`].
    pub drifted_snapshots: Vec<SnapshotDrift>,
    /// From [`negative_protected_balances`].
    pub negative_balances: Vec<NegativeBalance>,
}

impl ConsistencyReport {
    /// How many rows across all three checks — the number the paging
    /// decision and the Prometheus gauge both key off.
    pub fn violation_count(&self) -> usize {
        self.unbalanced_transactions.len()
            + self.drifted_snapshots.len()
            + self.negative_balances.len()
    }

    /// Whether every check came back empty.
    pub fn is_healthy(&self) -> bool {
        self.violation_count() == 0
    }
}

/// Run every consistency check and aggregate the result.
///
/// Three independent queries, not one transaction — there is nothing to keep
/// atomic between them, and each is cheap enough on its own that failing fast
/// on the first error (rather than gathering three partial reports under one
/// connection) is the simpler, equally correct choice.
///
/// # Errors
///
/// The first query failure, propagated. The caller (the hourly job) treats a
/// failure to check as seriously as a found violation — see its own docs.
pub async fn run_consistency_check(pool: &PgPool) -> Result<ConsistencyReport, sqlx::Error> {
    Ok(ConsistencyReport {
        unbalanced_transactions: unbalanced_posted_transactions(pool).await?,
        drifted_snapshots: snapshot_drift(pool).await?,
        negative_balances: negative_protected_balances(pool).await?,
    })
}

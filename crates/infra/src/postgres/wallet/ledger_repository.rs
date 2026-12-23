//! `PgLedgerRepository`: the Postgres adapter for the ledger itself (P7-02).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{
    Currency, IdempotencyKey, LedgerAccountId, LedgerTransactionId, Money, UserId,
};
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::entity::{
    LedgerAccount, LedgerEntry, LedgerTransaction, StoredLedgerTransaction,
};
use kudicall_domain::wallet::port::LedgerRepository;
use kudicall_domain::wallet::value_object::{
    EntryDirection, LedgerAccountKind, LedgerTransactionKind, NormalBalance,
};
use rust_decimal::Decimal;
use sqlx::PgPool;

use crate::postgres::map_sqlx;
use crate::postgres::wallet::types::{
    DbAccountKind, DbEntryDirection, DbInitiatedVia, DbTransactionKind, DbTransactionStatus,
};
use crate::postgres::wallet::{parse_currency, CHECK_VIOLATION};

/// Postgres-backed [`LedgerRepository`].
pub struct PgLedgerRepository {
    pool: PgPool,
}

impl PgLedgerRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

/// The one place the sign convention lives.
///
/// A balance is **normal-balance oriented**: a credit-normal account (a user
/// wallet) grows on credit, a debit-normal one (the settlement float) grows on
/// debit. This is deliberately not the raw `debit − credit` sum the conservation
/// property uses — see the O1 spec §4.4. Getting these two confused produces
/// balances that are individually plausible and collectively wrong, so the
/// conversion exists exactly once.
fn oriented(direction: EntryDirection, normal: NormalBalance, amount: Decimal) -> Decimal {
    if direction.increases(normal) {
        amount
    } else {
        -amount
    }
}

/// A ledger account's identity as far as arithmetic is concerned.
struct AccountFacts {
    kind: LedgerAccountKind,
    currency: Currency,
}

impl AccountFacts {
    fn normal_balance(&self) -> NormalBalance {
        self.kind.normal_balance()
    }
}

impl PgLedgerRepository {
    /// The kind and currency of an account, or [`DomainError::AccountNotFound`].
    async fn account_facts(
        &self,
        account_id: LedgerAccountId,
    ) -> Result<AccountFacts, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT kind AS "kind: DbAccountKind", currency
            FROM ledger_accounts
            WHERE id = $1
            "#,
            account_id.as_uuid()
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?
        .ok_or(DomainError::AccountNotFound)?;

        Ok(AccountFacts {
            kind: row.kind.into(),
            currency: parse_currency(&row.currency)?,
        })
    }

    /// The legs of a transaction, in insertion order.
    async fn entries_of(
        &self,
        transaction_id: LedgerTransactionId,
        currency: Currency,
    ) -> Result<Vec<LedgerEntry>, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT account_id, direction AS "direction: DbEntryDirection", amount
            FROM ledger_entries
            WHERE transaction_id = $1
            ORDER BY seq
            "#,
            transaction_id.as_uuid()
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        rows.into_iter()
            .map(|row| {
                LedgerEntry::new(
                    LedgerAccountId::from_uuid(row.account_id),
                    row.direction.into(),
                    Money::new(row.amount, currency)?,
                )
            })
            .collect()
    }

    /// Sum the posted entries against an account after `after_seq`, oriented to
    /// the account's normal balance.
    async fn posted_effect_after(
        &self,
        account_id: LedgerAccountId,
        after_seq: i64,
        normal: NormalBalance,
    ) -> Result<Decimal, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT e.direction AS "direction: DbEntryDirection", e.amount
            FROM ledger_entries e
            JOIN ledger_transactions t ON t.id = e.transaction_id
            WHERE e.account_id = $1
              AND e.seq > $2
              AND t.status = 'posted'::ledger_tx_status
            "#,
            account_id.as_uuid(),
            after_seq
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(rows.into_iter().fold(Decimal::ZERO, |total, row| {
            total + oriented(row.direction.into(), normal, row.amount)
        }))
    }
}

#[async_trait]
impl LedgerRepository for PgLedgerRepository {
    async fn append(&self, transaction: &LedgerTransaction) -> Result<(), DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;

        sqlx::query!(
            r#"
            INSERT INTO ledger_transactions
                (id, kind, status, currency, idempotency_key, initiated_by,
                 initiated_via, reverses, description, created_at, posted_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
            "#,
            transaction.id().as_uuid(),
            DbTransactionKind::from(transaction.kind()) as DbTransactionKind,
            DbTransactionStatus::from(transaction.status()) as DbTransactionStatus,
            transaction.currency().code(),
            transaction.idempotency_key().map(|key| key.as_uuid()),
            transaction.initiated_by().map(|user| user.as_uuid()),
            DbInitiatedVia::from(transaction.initiated_via()) as DbInitiatedVia,
            transaction.reverses().map(|id| id.as_uuid()),
            transaction.description(),
            transaction.created_at(),
            transaction.posted_at(),
        )
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        for entry in transaction.entries() {
            sqlx::query!(
                r#"
                INSERT INTO ledger_entries
                    (id, transaction_id, account_id, direction, amount, created_at)
                VALUES ($1, $2, $3, $4, $5, $6)
                "#,
                uuid::Uuid::new_v4(),
                transaction.id().as_uuid(),
                entry.account_id().as_uuid(),
                DbEntryDirection::from(entry.direction()) as DbEntryDirection,
                entry.amount().amount(),
                transaction.created_at(),
            )
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;
        }

        // The balancing trigger is deferred, so it fires here and not before.
        // A check violation at this point means our own legs did not balance,
        // which is a bug in us: it maps to `UnbalancedTransaction` (a 500), not
        // to an opaque storage error.
        tx.commit().await.map_err(|error| {
            let is_unbalanced = error
                .as_database_error()
                .and_then(|db| db.code())
                .is_some_and(|code| code == CHECK_VIOLATION);

            if is_unbalanced {
                match (transaction.total_debits(), transaction.total_credits()) {
                    (Ok(debits), Ok(credits)) => {
                        DomainError::UnbalancedTransaction { debits, credits }
                    }
                    _ => map_sqlx(error),
                }
            } else {
                map_sqlx(error)
            }
        })
    }

    async fn find(
        &self,
        id: LedgerTransactionId,
    ) -> Result<Option<LedgerTransaction>, DomainError> {
        let Some(row) = sqlx::query!(
            r#"
            SELECT id, kind AS "kind: DbTransactionKind", status AS "status: DbTransactionStatus",
                   currency, idempotency_key, initiated_by,
                   initiated_via AS "initiated_via: DbInitiatedVia", reverses,
                   description, created_at, posted_at
            FROM ledger_transactions
            WHERE id = $1
            "#,
            id.as_uuid()
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?
        else {
            return Ok(None);
        };

        let currency = parse_currency(&row.currency)?;
        let entries = self.entries_of(id, currency).await?;

        LedgerTransaction::from_stored(StoredLedgerTransaction {
            id: LedgerTransactionId::from_uuid(row.id),
            kind: row.kind.into(),
            status: row.status.into(),
            entries,
            idempotency_key: row.idempotency_key.map(IdempotencyKey::from_uuid),
            initiated_by: row.initiated_by.map(UserId::from_uuid),
            initiated_via: row.initiated_via.into(),
            reverses: row.reverses.map(LedgerTransactionId::from_uuid),
            description: row.description,
            created_at: row.created_at,
            posted_at: row.posted_at,
        })
        .map(Some)
    }

    async fn find_by_idempotency_key(
        &self,
        key: IdempotencyKey,
    ) -> Result<Option<LedgerTransaction>, DomainError> {
        let Some(id) = sqlx::query_scalar!(
            "SELECT id FROM ledger_transactions WHERE idempotency_key = $1",
            key.as_uuid()
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?
        else {
            return Ok(None);
        };

        self.find(LedgerTransactionId::from_uuid(id)).await
    }

    async fn balance(&self, account_id: LedgerAccountId) -> Result<Money, DomainError> {
        let facts = self.account_facts(account_id).await?;

        let snapshot = sqlx::query!(
            r#"
            SELECT balance, last_entry_seq
            FROM ledger_balance_snapshots
            WHERE account_id = $1
            "#,
            account_id.as_uuid()
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        // An account with no snapshot row reads as zero rather than as an
        // error: the snapshot is a cache, and a missing cache is not a missing
        // account.
        let (base, after_seq) = snapshot
            .map(|row| (row.balance, row.last_entry_seq))
            .unwrap_or((Decimal::ZERO, 0));

        let tail = self
            .posted_effect_after(account_id, after_seq, facts.normal_balance())
            .await?;

        Money::new(base + tail, facts.currency).map_err(DomainError::from)
    }

    async fn recompute_balance(&self, account_id: LedgerAccountId) -> Result<Money, DomainError> {
        let facts = self.account_facts(account_id).await?;
        let total = self
            .posted_effect_after(account_id, 0, facts.normal_balance())
            .await?;

        Money::new(total, facts.currency).map_err(DomainError::from)
    }

    async fn find_account(
        &self,
        account_id: LedgerAccountId,
    ) -> Result<Option<LedgerAccount>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, kind AS "kind: DbAccountKind", owner_user_id, currency, active
            FROM ledger_accounts
            WHERE id = $1
            "#,
            account_id.as_uuid()
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        row.map(|row| {
            LedgerAccount::from_stored(
                LedgerAccountId::from_uuid(row.id),
                row.kind.into(),
                row.owner_user_id.map(UserId::from_uuid),
                parse_currency(&row.currency)?,
                row.active,
            )
        })
        .transpose()
    }

    async fn find_platform_account(
        &self,
        kind: LedgerAccountKind,
        currency: Currency,
    ) -> Result<Option<LedgerAccount>, DomainError> {
        // A user wallet has no single platform instance, so asking for one is a
        // caller error rather than an empty result.
        if kind.is_user_owned() {
            return Err(DomainError::UnexpectedAccountKind);
        }

        let row = sqlx::query!(
            r#"
            SELECT id, kind AS "kind: DbAccountKind", owner_user_id, currency, active
            FROM ledger_accounts
            WHERE kind = $1 AND currency = $2
            "#,
            DbAccountKind::from(kind) as DbAccountKind,
            currency.code()
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        row.map(|row| {
            LedgerAccount::from_stored(
                LedgerAccountId::from_uuid(row.id),
                row.kind.into(),
                row.owner_user_id.map(UserId::from_uuid),
                parse_currency(&row.currency)?,
                row.active,
            )
        })
        .transpose()
    }

    async fn find_since(
        &self,
        kind: LedgerTransactionKind,
        since: DateTime<Utc>,
    ) -> Result<Vec<LedgerTransaction>, DomainError> {
        let ids = sqlx::query_scalar!(
            r#"
            SELECT id FROM ledger_transactions
            WHERE kind = $1 AND created_at >= $2
            "#,
            DbTransactionKind::from(kind) as DbTransactionKind,
            since,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        // One `find` per id rather than a bulk join: this runs on a
        // reconciliation job's own cadence (hourly-ish), not a request path,
        // and reuses `find`'s own entry-loading rather than duplicating it.
        let mut transactions = Vec::with_capacity(ids.len());
        for id in ids {
            if let Some(transaction) = self.find(LedgerTransactionId::from_uuid(id)).await? {
                transactions.push(transaction);
            }
        }
        Ok(transactions)
    }
}

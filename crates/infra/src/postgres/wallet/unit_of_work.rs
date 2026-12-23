//! `PgWalletUnitOfWork`: the transactional surface every money movement runs
//! inside (the O3d half of P7-03/04/05).
//!
//! One `sqlx::Transaction` per movement. The idempotency claim, the ledger
//! entries, the snapshot updates and the completion record all land in that one
//! transaction, so a movement is exactly-once against a single commit and a
//! crash anywhere in the middle leaves nothing behind.

use async_trait::async_trait;
use kudicall_common::{
    Currency, IdempotencyKey, LedgerAccountId, LedgerTransactionId, Money, UserId, WalletId,
};
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::entity::{
    BalanceSnapshot, LedgerAccount, LedgerEntry, LedgerTransaction, StoredLedgerTransaction, Wallet,
};
use kudicall_domain::wallet::port::{
    CachedResponse, IdempotencyOutcome, OutboxMessage, RequestFingerprint, WalletTx,
    WalletUnitOfWork,
};
use kudicall_domain::wallet::value_object::LedgerAccountKind;
use sqlx::{PgPool, Postgres, Transaction};

use crate::postgres::map_sqlx;
use crate::postgres::wallet::idempotency_store::{classify_existing, complete_claim, try_claim};
use crate::postgres::wallet::outbox::insert_message;
use crate::postgres::wallet::types::{
    DbAccountKind, DbEntryDirection, DbInitiatedVia, DbTransactionKind, DbTransactionStatus,
};
use crate::postgres::wallet::{parse_currency, snapshot_from_row, CHECK_VIOLATION};

/// Opens wallet transactions against Postgres.
pub struct PgWalletUnitOfWork {
    pool: PgPool,
}

impl PgWalletUnitOfWork {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl WalletUnitOfWork for PgWalletUnitOfWork {
    async fn begin(&self) -> Result<Box<dyn WalletTx>, DomainError> {
        let tx = self.pool.begin().await.map_err(map_sqlx)?;
        Ok(Box::new(PgWalletTx { tx }))
    }
}

/// A live movement. Dropping this without [`WalletTx::commit`] rolls back
/// everything it did, claim included.
struct PgWalletTx {
    tx: Transaction<'static, Postgres>,
}

#[async_trait]
impl WalletTx for PgWalletTx {
    async fn claim_idempotency(
        &mut self,
        user_id: UserId,
        key: IdempotencyKey,
        endpoint: &str,
        fingerprint: &RequestFingerprint,
    ) -> Result<IdempotencyOutcome, DomainError> {
        if try_claim(&mut *self.tx, user_id, key, endpoint, fingerprint).await? {
            return Ok(IdempotencyOutcome::Started);
        }
        classify_existing(&mut *self.tx, user_id, key, endpoint, fingerprint).await
    }

    async fn complete_idempotency(
        &mut self,
        user_id: UserId,
        key: IdempotencyKey,
        response: CachedResponse,
    ) -> Result<(), DomainError> {
        complete_claim(&mut *self.tx, user_id, key, response).await
    }

    async fn find_wallet(
        &mut self,
        user_id: UserId,
        currency: Currency,
    ) -> Result<Option<Wallet>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, user_id, account_id, currency
            FROM wallets
            WHERE user_id = $1 AND currency = $2
            "#,
            user_id.as_uuid(),
            currency.code()
        )
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        row.map(|row| {
            Ok(Wallet::from_stored(
                WalletId::from_uuid(row.id),
                UserId::from_uuid(row.user_id),
                LedgerAccountId::from_uuid(row.account_id),
                parse_currency(&row.currency)?,
            ))
        })
        .transpose()
    }

    async fn open_wallet(
        &mut self,
        wallet: &Wallet,
        account: &LedgerAccount,
    ) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO ledger_accounts (id, kind, owner_user_id, currency, active)
            VALUES ($1, $2, $3, $4, $5)
            "#,
            account.id().as_uuid(),
            DbAccountKind::from(account.kind()) as DbAccountKind,
            account.owner_user_id().map(|user| user.as_uuid()),
            account.currency().code(),
            account.is_active(),
        )
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        sqlx::query!(
            r#"
            INSERT INTO ledger_balance_snapshots (account_id, balance, last_entry_seq)
            VALUES ($1, 0, 0)
            "#,
            account.id().as_uuid()
        )
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        sqlx::query!(
            r#"
            INSERT INTO wallets (id, user_id, account_id, currency)
            VALUES ($1, $2, $3, $4)
            "#,
            wallet.id().as_uuid(),
            wallet.user_id().as_uuid(),
            wallet.account_id().as_uuid(),
            wallet.currency().code(),
        )
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        Ok(())
    }

    async fn find_account(
        &mut self,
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
        .fetch_optional(&mut *self.tx)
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
        &mut self,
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
        .fetch_optional(&mut *self.tx)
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

    async fn lock_snapshots(
        &mut self,
        account_ids: &[LedgerAccountId],
    ) -> Result<Vec<BalanceSnapshot>, DomainError> {
        // Canonical lock ordering: sort, deduplicate, then take the rows one at
        // a time in that order.
        //
        // One statement with `WHERE id = ANY(...) ORDER BY id FOR UPDATE` looks
        // tidier, but PostgreSQL does not promise that rows are locked in the
        // sorted output order — the lock is taken as each row is fetched, and
        // which plan produces them is the planner's business. A loop makes the
        // order the thing it must be: ours, not the planner's. Two extra round
        // trips for a two-account transfer is a fair price for a deadlock that
        // cannot happen.
        let mut ordered: Vec<LedgerAccountId> = account_ids.to_vec();
        ordered.sort_by_key(|id| id.as_uuid());
        ordered.dedup();

        let mut snapshots = Vec::with_capacity(ordered.len());
        for account_id in ordered {
            let row = sqlx::query!(
                r#"
                SELECT s.account_id, s.balance, s.last_entry_seq, s.updated_at, a.currency
                FROM ledger_balance_snapshots s
                JOIN ledger_accounts a ON a.id = s.account_id
                WHERE s.account_id = $1
                FOR UPDATE OF s
                "#,
                account_id.as_uuid()
            )
            .fetch_optional(&mut *self.tx)
            .await
            .map_err(map_sqlx)?
            .ok_or(DomainError::AccountNotFound)?;

            snapshots.push(snapshot_from_row(
                LedgerAccountId::from_uuid(row.account_id),
                row.balance,
                row.last_entry_seq,
                row.updated_at,
                parse_currency(&row.currency)?,
            )?);
        }

        Ok(snapshots)
    }

    async fn pending_debits(&mut self, account_id: LedgerAccountId) -> Result<Money, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT a.currency,
                   COALESCE((
                       SELECT SUM(e.amount)
                       FROM ledger_entries e
                       JOIN ledger_transactions t ON t.id = e.transaction_id
                       WHERE e.account_id = a.id
                         AND e.direction = 'debit'::entry_direction
                         AND t.status = 'pending'::ledger_tx_status
                   ), 0) AS "total!"
            FROM ledger_accounts a
            WHERE a.id = $1
            "#,
            account_id.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(map_sqlx)?
        .ok_or(DomainError::AccountNotFound)?;

        Money::new(row.total, parse_currency(&row.currency)?).map_err(DomainError::from)
    }

    async fn append(&mut self, transaction: &LedgerTransaction) -> Result<Vec<u64>, DomainError> {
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
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        // Sequences are returned in entry order, so the caller can advance each
        // affected snapshot's high-water mark without guessing.
        let mut sequences = Vec::with_capacity(transaction.entries().len());
        for entry in transaction.entries() {
            let seq = sqlx::query_scalar!(
                r#"
                INSERT INTO ledger_entries
                    (id, transaction_id, account_id, direction, amount, created_at)
                VALUES ($1, $2, $3, $4, $5, $6)
                RETURNING seq
                "#,
                uuid::Uuid::new_v4(),
                transaction.id().as_uuid(),
                entry.account_id().as_uuid(),
                DbEntryDirection::from(entry.direction()) as DbEntryDirection,
                entry.amount().amount(),
                transaction.created_at(),
            )
            .fetch_one(&mut *self.tx)
            .await
            .map_err(map_sqlx)?;

            sequences.push(u64::try_from(seq).map_err(|_| {
                DomainError::Storage("negative entry sequence from the database".to_string())
            })?);
        }

        Ok(sequences)
    }

    async fn find_transaction_for_update(
        &mut self,
        id: LedgerTransactionId,
    ) -> Result<Option<(LedgerTransaction, Vec<u64>)>, DomainError> {
        let Some(row) = sqlx::query!(
            r#"
            SELECT id, kind AS "kind: DbTransactionKind", status AS "status: DbTransactionStatus",
                   currency, idempotency_key, initiated_by,
                   initiated_via AS "initiated_via: DbInitiatedVia", reverses,
                   description, created_at, posted_at
            FROM ledger_transactions
            WHERE id = $1
            FOR UPDATE
            "#,
            id.as_uuid()
        )
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(map_sqlx)?
        else {
            return Ok(None);
        };

        let currency = parse_currency(&row.currency)?;

        // Entries are immutable once appended, so unlike
        // `append` this does not lock them — only the transaction's status row
        // can change under us. Their sequences are already fixed; this reads
        // the ones `append` assigned, rather than assigning fresh ones.
        let entry_rows = sqlx::query!(
            r#"
            SELECT account_id, direction AS "direction: DbEntryDirection", amount, seq
            FROM ledger_entries
            WHERE transaction_id = $1
            ORDER BY seq
            "#,
            id.as_uuid()
        )
        .fetch_all(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        let mut entries = Vec::with_capacity(entry_rows.len());
        let mut sequences = Vec::with_capacity(entry_rows.len());
        for entry_row in entry_rows {
            entries.push(LedgerEntry::new(
                LedgerAccountId::from_uuid(entry_row.account_id),
                entry_row.direction.into(),
                Money::new(entry_row.amount, currency)?,
            )?);
            sequences.push(u64::try_from(entry_row.seq).map_err(|_| {
                DomainError::Storage("negative entry sequence from the database".to_string())
            })?);
        }

        let transaction = LedgerTransaction::from_stored(StoredLedgerTransaction {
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
        })?;

        Ok(Some((transaction, sequences)))
    }

    async fn save_transaction_status(
        &mut self,
        transaction: &LedgerTransaction,
    ) -> Result<(), DomainError> {
        let updated = sqlx::query!(
            r#"
            UPDATE ledger_transactions
            SET status = $2, posted_at = $3
            WHERE id = $1
            "#,
            transaction.id().as_uuid(),
            DbTransactionStatus::from(transaction.status()) as DbTransactionStatus,
            transaction.posted_at(),
        )
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?
        .rows_affected();

        if updated == 0 {
            // The row `find_transaction_for_update` locked is gone by the time
            // this runs — unreachable within one transaction, but the adapter
            // must not assume that from the outside.
            return Err(DomainError::InvalidStatusTransition);
        }
        Ok(())
    }

    async fn save_snapshot(&mut self, snapshot: &BalanceSnapshot) -> Result<(), DomainError> {
        let last_entry_seq = i64::try_from(snapshot.last_entry_seq()).map_err(|_| {
            DomainError::Storage("entry sequence exceeds the column's range".to_string())
        })?;

        let updated = sqlx::query!(
            r#"
            UPDATE ledger_balance_snapshots
            SET balance = $2, last_entry_seq = $3, updated_at = $4
            WHERE account_id = $1
            "#,
            snapshot.account_id().as_uuid(),
            snapshot.balance().amount(),
            last_entry_seq,
            snapshot.updated_at(),
        )
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?
        .rows_affected();

        if updated == 0 {
            // A snapshot the movement believed it had locked is gone. Committing
            // the entries without their balance would leave the cache silently
            // behind the ledger.
            return Err(DomainError::AccountNotFound);
        }
        Ok(())
    }

    async fn enqueue_outbox(&mut self, message: &OutboxMessage) -> Result<(), DomainError> {
        insert_message(&mut self.tx, message).await
    }

    async fn commit(self: Box<Self>) -> Result<(), DomainError> {
        // The balancing trigger is deferred, so it fires here. A check violation
        // at this point is our own legs failing to balance — a bug in us, and a
        // 500, not an opaque storage error.
        self.tx.commit().await.map_err(|error| {
            let is_check_violation = error
                .as_database_error()
                .and_then(|db| db.code())
                .is_some_and(|code| code == CHECK_VIOLATION);

            if is_check_violation {
                DomainError::Storage(format!("the database refused the movement: {error}"))
            } else {
                map_sqlx(error)
            }
        })
    }
}

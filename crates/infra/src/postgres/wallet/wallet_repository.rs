//! `PgWalletRepository`: the Postgres adapter for user wallets and their
//! balance snapshots (P7-03).

use async_trait::async_trait;
use kudicall_common::{Currency, LedgerAccountId, Money, UserId, WalletId};
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::entity::{BalanceSnapshot, LedgerAccount, Wallet};
use kudicall_domain::wallet::port::WalletRepository;

use sqlx::{PgPool, Postgres, Transaction};

use crate::postgres::map_sqlx;
use crate::postgres::wallet::types::DbAccountKind;
use crate::postgres::wallet::{parse_currency, snapshot_from_row};

/// Postgres-backed [`WalletRepository`].
pub struct PgWalletRepository {
    pool: PgPool,
}

impl PgWalletRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Lock an account's snapshot row for the rest of the caller's transaction.
    ///
    /// This is the lock every money path takes **before** checking a balance and
    /// holds until `COMMIT`. It is an inherent method rather than
    /// a port method because a lock without the transaction that owns it is
    /// meaningless, and the transactional unit of work is deliberately deferred
    /// until its first real caller shapes it (O1 spec §2, O3d).
    ///
    /// It is also the serialisation point that makes `ledger_entries.seq`
    /// meaningful: take this lock before inserting entries and per-account
    /// sequence order equals per-account commit order.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`], or [`DomainError::AccountNotFound`] if there is
    /// no snapshot row to lock.
    pub async fn snapshot_for_update(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        account_id: LedgerAccountId,
    ) -> Result<BalanceSnapshot, DomainError> {
        // One statement, inside the caller's transaction: the currency comes
        // from the join rather than a second query on the pool. Acquiring
        // another connection while holding a row lock is how a pool deadlocks
        // itself under load.
        //
        // `FOR UPDATE OF s` locks the snapshot row only. Locking the account
        // row too would serialise every reader of an account's kind against
        // every writer of its balance, for no gain.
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
        .fetch_optional(&mut **tx)
        .await
        .map_err(map_sqlx)?
        .ok_or(DomainError::AccountNotFound)?;

        snapshot_from_row(
            LedgerAccountId::from_uuid(row.account_id),
            row.balance,
            row.last_entry_seq,
            row.updated_at,
            parse_currency(&row.currency)?,
        )
    }

    /// The currency an account is denominated in.
    async fn account_currency(&self, account_id: LedgerAccountId) -> Result<Currency, DomainError> {
        let code = sqlx::query_scalar!(
            "SELECT currency FROM ledger_accounts WHERE id = $1",
            account_id.as_uuid()
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?
        .ok_or(DomainError::AccountNotFound)?;

        parse_currency(&code)
    }
}

#[async_trait]
impl WalletRepository for PgWalletRepository {
    async fn find_by_user(
        &self,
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
        .fetch_optional(&self.pool)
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

    async fn create(&self, wallet: &Wallet, account: &LedgerAccount) -> Result<(), DomainError> {
        // All three rows or none: a wallet pointing at a missing account, or an
        // account with no snapshot, is a balance read that fails at the worst
        // possible moment.
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;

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
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        sqlx::query!(
            r#"
            INSERT INTO ledger_balance_snapshots (account_id, balance, last_entry_seq)
            VALUES ($1, 0, 0)
            "#,
            account.id().as_uuid()
        )
        .execute(&mut *tx)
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
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        tx.commit().await.map_err(map_sqlx)
    }

    async fn snapshot(
        &self,
        account_id: LedgerAccountId,
    ) -> Result<Option<BalanceSnapshot>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT s.account_id, s.balance, s.last_entry_seq, s.updated_at, a.currency
            FROM ledger_balance_snapshots s
            JOIN ledger_accounts a ON a.id = s.account_id
            WHERE s.account_id = $1
            "#,
            account_id.as_uuid()
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        row.map(|row| {
            snapshot_from_row(
                LedgerAccountId::from_uuid(row.account_id),
                row.balance,
                row.last_entry_seq,
                row.updated_at,
                parse_currency(&row.currency)?,
            )
        })
        .transpose()
    }

    async fn pending_debits(&self, account_id: LedgerAccountId) -> Result<Money, DomainError> {
        let currency = self.account_currency(account_id).await?;

        // COALESCE, because an account with no pending debits must read as zero
        // rather than as an absent row the caller has to interpret.
        let total = sqlx::query_scalar!(
            r#"
            SELECT COALESCE(SUM(e.amount), 0) AS "total!"
            FROM ledger_entries e
            JOIN ledger_transactions t ON t.id = e.transaction_id
            WHERE e.account_id = $1
              AND e.direction = 'debit'::entry_direction
              AND t.status = 'pending'::ledger_tx_status
            "#,
            account_id.as_uuid()
        )
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Money::new(total, currency).map_err(DomainError::from)
    }
}

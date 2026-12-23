//! `PgStellarWatcherCursorStore`: where the Stellar deposit watcher left off.

use async_trait::async_trait;
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::port::StellarWatcherCursorStore;
use kudicall_domain::wallet::value_object::StellarAddress;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`StellarWatcherCursorStore`].
pub struct PgStellarWatcherCursorStore {
    pool: PgPool,
}

impl PgStellarWatcherCursorStore {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl StellarWatcherCursorStore for PgStellarWatcherCursorStore {
    async fn load(&self, account: &StellarAddress) -> Result<Option<String>, DomainError> {
        sqlx::query_scalar!(
            "SELECT paging_token FROM stellar_watcher_cursors WHERE account = $1",
            account.as_str()
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)
    }

    async fn save(&self, account: &StellarAddress, paging_token: &str) -> Result<(), DomainError> {
        // An upsert: the first save for an account creates its row, and every later
        // one moves it. Keyed by account, so a rotated platform address starts from
        // nothing instead of inheriting a cursor from a stream it was never on.
        sqlx::query!(
            r#"
            INSERT INTO stellar_watcher_cursors (account, paging_token)
            VALUES ($1, $2)
            ON CONFLICT (account)
            DO UPDATE SET paging_token = EXCLUDED.paging_token, updated_at = now()
            "#,
            account.as_str(),
            paging_token,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }
}

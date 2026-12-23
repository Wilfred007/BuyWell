//! `PgStoreCallSettingsProvider`: resolves a store's call-waiting settings.
//!
//! `store_call_settings` is keyed by `user_id` (legacy's per-owner model, kept as
//! the migration comment on `20260831000005_add_call_settings.sql`
//! documents), not by store. Resolution is `StoreId -> stores.owner_user_id
//! -> store_call_settings.user_id`, done in one join so a missing store or a
//! missing settings row both fall out as the same `None` — this provider
//! never invents a default `StoreCallSettings` for either case.

use async_trait::async_trait;
use kudicall_common::StoreId;
use kudicall_domain::calls::port::{StoreCallSettings, StoreCallSettingsProvider};
use kudicall_domain::error::DomainError;
use sqlx::PgPool;

use crate::postgres::calls::types;
use crate::postgres::map_sqlx;

/// Postgres-backed [`StoreCallSettingsProvider`].
pub struct PgStoreCallSettingsProvider {
    pool: PgPool,
}

impl PgStoreCallSettingsProvider {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl StoreCallSettingsProvider for PgStoreCallSettingsProvider {
    async fn get_for_store(
        &self,
        store_id: StoreId,
    ) -> Result<Option<StoreCallSettings>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT
                cs.call_waiting_enabled, cs.queue_enabled, cs.max_queue_size,
                cs.queue_timeout_seconds
            FROM stores s
            JOIN store_call_settings cs ON cs.user_id = s.owner_user_id
            WHERE s.id = $1
            "#,
            store_id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        row.map(|row| {
            types::hydrate_store_call_settings(
                row.call_waiting_enabled,
                row.queue_enabled,
                row.max_queue_size,
                row.queue_timeout_seconds,
            )
        })
        .transpose()
    }
}

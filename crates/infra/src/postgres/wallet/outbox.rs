//! `PgOutbox`: the Postgres adapter for the transactional outbox (P7-05).

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{LedgerTransactionId, OutboxMessageId};
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::port::{
    ClaimedOutboxMessage, Outbox, OutboxMessage, OutboxMessageKind,
};
use sqlx::{PgPool, Postgres, Transaction};

use crate::postgres::map_sqlx;
use crate::postgres::wallet::types::DbOutboxStatus;

/// A message a worker has taken responsibility for.
///
/// Carries `attempts` because the backoff policy is the worker's, not the
/// adapter's: how long to wait and when to give up are decisions that belong
/// where they can be read, not buried in SQL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClaimedMessage {
    /// The message's identifier.
    pub id: OutboxMessageId,
    /// What kind of side effect it represents.
    pub kind: String,
    /// The encoded payload, exactly as enqueued.
    pub payload: String,
    /// How many attempts have already been made, including none.
    pub attempts: i32,
}

/// Insert one message into `outbox`, in whatever transaction the caller hands
/// over.
///
/// Shared by [`PgOutbox::enqueue_in`] and by `PgWalletTx::enqueue_outbox` in
/// [`unit_of_work`](crate::postgres::wallet), so the two cannot drift into
/// disagreeing about the row a queued side effect produces — which for a payout
/// would mean the worker reading a shape it was not written.
pub(crate) async fn insert_message(
    tx: &mut Transaction<'_, Postgres>,
    message: &OutboxMessage,
) -> Result<(), DomainError> {
    sqlx::query!(
        r#"
        INSERT INTO outbox (id, kind, payload, status, next_attempt_at, created_at)
        VALUES ($1, $2, $3::text::jsonb, 'pending'::outbox_status, $4, $4)
        "#,
        message.id().as_uuid(),
        message.kind().as_str(),
        message.payload(),
        message.created_at(),
    )
    .execute(&mut **tx)
    .await
    .map_err(map_sqlx)?;
    Ok(())
}

/// Postgres-backed [`Outbox`].
pub struct PgOutbox {
    pool: PgPool,
}

impl PgOutbox {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Enqueue **inside the caller's open transaction**.
    ///
    /// This is the method money paths must use: the message commits with the
    /// ledger entries or not at all. The port's own [`Outbox::enqueue`] cannot
    /// take a transaction — the transactional unit of work is deferred to O3d —
    /// so until then this inherent method is the transactional half and the
    /// port method is for callers with nothing to be atomic with.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    pub async fn enqueue_in(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        message: &OutboxMessage,
    ) -> Result<(), DomainError> {
        insert_message(tx, message).await
    }

    /// Claim up to `limit` due messages for delivery.
    ///
    /// `FOR UPDATE SKIP LOCKED` is what lets several replicas drain one queue:
    /// a row another worker already holds is skipped rather than waited for, so
    /// no two workers dispatch the same payout and no worker blocks behind one.
    ///
    /// The claim runs in its own transaction, which commits before this returns.
    /// Delivery is therefore **at-least-once**: a worker that crashes after
    /// dispatching but before marking will dispatch again, which is why every
    /// instruction carries an idempotency key the provider honours.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    pub async fn claim(
        &self,
        limit: i64,
        now: DateTime<Utc>,
    ) -> Result<Vec<ClaimedMessage>, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;

        let rows = sqlx::query!(
            r#"
            SELECT id, kind, payload::text AS "payload!", attempts
            FROM outbox
            WHERE status = 'pending'::outbox_status
              AND next_attempt_at <= $1
            ORDER BY next_attempt_at
            LIMIT $2
            FOR UPDATE SKIP LOCKED
            "#,
            now,
            limit
        )
        .fetch_all(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        tx.commit().await.map_err(map_sqlx)?;

        Ok(rows
            .into_iter()
            .map(|row| ClaimedMessage {
                id: OutboxMessageId::from_uuid(row.id),
                kind: row.kind,
                payload: row.payload,
                attempts: row.attempts,
            })
            .collect())
    }

    /// Whether a message is in the terminal `dead` state.
    ///
    /// Exposed for the alerting path and for tests: a dead message is the one
    /// state a human has to look at.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    pub async fn is_dead(&self, id: OutboxMessageId) -> Result<bool, DomainError> {
        let status = sqlx::query_scalar!(
            r#"SELECT status AS "status: DbOutboxStatus" FROM outbox WHERE id = $1"#,
            id.as_uuid()
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(status == Some(DbOutboxStatus::Dead))
    }
}

/// The lowercase label the `kind` column stores for a domain message kind.
fn kind_label(kind: OutboxMessageKind) -> &'static str {
    kind.as_str()
}

#[async_trait]
impl Outbox for PgOutbox {
    async fn claim(
        &self,
        limit: u32,
        now: DateTime<Utc>,
    ) -> Result<Vec<ClaimedOutboxMessage>, DomainError> {
        // Delegates to the inherent method (resolved directly, not through
        // this trait — Rust prefers inherent methods, so this cannot recurse)
        // and converts its adapter-shaped `ClaimedMessage` into the domain's
        // typed `ClaimedOutboxMessage`, the same split `enqueue`/`enqueue_in`
        // already draws between "the port's surface" and "what infra itself
        // needs".
        let claimed = self.claim(i64::from(limit), now).await?;
        claimed
            .into_iter()
            .map(|message| {
                let kind = OutboxMessageKind::parse(&message.kind).ok_or_else(|| {
                    DomainError::Storage(format!(
                        "outbox message {} has an unrecognised kind: {}",
                        message.id, message.kind
                    ))
                })?;
                let attempts = u32::try_from(message.attempts).map_err(|_| {
                    DomainError::Storage(format!(
                        "outbox message {} has a negative attempt count: {}",
                        message.id, message.attempts
                    ))
                })?;
                Ok(ClaimedOutboxMessage::new(
                    message.id,
                    kind,
                    message.payload,
                    attempts,
                ))
            })
            .collect()
    }

    async fn claim_kind(
        &self,
        kind: OutboxMessageKind,
        limit: u32,
        now: DateTime<Utc>,
    ) -> Result<Vec<ClaimedOutboxMessage>, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT id, payload::text AS "payload!", attempts
            FROM outbox
            WHERE status = 'pending'::outbox_status
              AND kind = $1
              AND next_attempt_at <= $2
            ORDER BY next_attempt_at
            LIMIT $3
            FOR UPDATE SKIP LOCKED
            "#,
            kind.as_str(),
            now,
            i64::from(limit),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        rows.into_iter()
            .map(|row| {
                let attempts = u32::try_from(row.attempts).map_err(|_| {
                    DomainError::Storage(format!(
                        "outbox message {} has a negative attempt count: {}",
                        row.id, row.attempts
                    ))
                })?;
                Ok(ClaimedOutboxMessage::new(
                    OutboxMessageId::from_uuid(row.id),
                    kind,
                    row.payload,
                    attempts,
                ))
            })
            .collect()
    }

    async fn enqueue(&self, message: &OutboxMessage) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO outbox (id, kind, payload, status, next_attempt_at, created_at)
            VALUES ($1, $2, $3::text::jsonb, 'pending'::outbox_status, $4, $4)
            "#,
            message.id().as_uuid(),
            kind_label(message.kind()),
            message.payload(),
            message.created_at(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn mark_dispatched(
        &self,
        id: OutboxMessageId,
        at: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        let updated = sqlx::query!(
            r#"
            UPDATE outbox
            SET status = 'dispatched'::outbox_status,
                dispatched_at = $2,
                attempts = attempts + 1
            WHERE id = $1 AND status <> 'dispatched'::outbox_status
            "#,
            id.as_uuid(),
            at
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?
        .rows_affected();

        if updated == 0 {
            // Either the message is unknown or it was already dispatched.
            // Delivery is at-least-once, so a repeat mark is expected rather
            // than exceptional — but an unknown id is a real fault, and the two
            // are separated here rather than both passing in silence.
            let exists = sqlx::query_scalar!("SELECT 1 FROM outbox WHERE id = $1", id.as_uuid())
                .fetch_optional(&self.pool)
                .await
                .map_err(map_sqlx)?
                .is_some();
            if !exists {
                return Err(DomainError::Storage(
                    "no such outbox message to mark dispatched".to_string(),
                ));
            }
        }
        Ok(())
    }

    async fn mark_failed(
        &self,
        id: OutboxMessageId,
        next_attempt_at: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        // Back to `pending`, not `failed`: `failed` would drop the row out of
        // the partial index the claim query scans, and the whole point of
        // recording `next_attempt_at` is that it will be claimed again.
        let updated = sqlx::query!(
            r#"
            UPDATE outbox
            SET status = 'pending'::outbox_status,
                attempts = attempts + 1,
                next_attempt_at = $2
            WHERE id = $1 AND status <> 'dispatched'::outbox_status
            "#,
            id.as_uuid(),
            next_attempt_at
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?
        .rows_affected();

        if updated == 0 {
            return Err(DomainError::Storage(
                "no deliverable outbox message to reschedule".to_string(),
            ));
        }
        Ok(())
    }

    async fn find_payout_payload_by_debit_transaction(
        &self,
        debit_transaction_id: LedgerTransactionId,
    ) -> Result<Option<String>, DomainError> {
        sqlx::query_scalar!(
            r#"
            SELECT payload::text AS "payload!"
            FROM outbox
            WHERE kind = 'payout'
              AND payload ->> 'debit_transaction_id' = $1
            LIMIT 1
            "#,
            debit_transaction_id.as_uuid().to_string()
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)
    }

    async fn mark_dead(&self, id: OutboxMessageId, at: DateTime<Utc>) -> Result<(), DomainError> {
        let updated = sqlx::query!(
            r#"
            UPDATE outbox
            SET status = 'dead'::outbox_status,
                attempts = attempts + 1,
                last_error = COALESCE(last_error, 'attempts exhausted'),
                next_attempt_at = $2
            WHERE id = $1 AND status <> 'dispatched'::outbox_status
            "#,
            id.as_uuid(),
            at
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?
        .rows_affected();

        if updated == 0 {
            return Err(DomainError::Storage(
                "no deliverable outbox message to abandon".to_string(),
            ));
        }
        Ok(())
    }
}

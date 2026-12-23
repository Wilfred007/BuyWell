//! `PgCallQueueRepository`: the Postgres adapter for store call waiting.
//!
//! Every operation that changes a store's active queue membership (add,
//! cancel, expire) locks that store's row in `stores` before touching any
//! `call_queue_entries` row for it. This crate's canonical lock order — sort by
//! `StoreId` before locking more than one store row (see
//! [`crate::postgres::wallet::PgWalletUnitOfWork`]'s `lock_snapshots`) — is
//! what lets [`cleanup_expired_entries`] safely process many stores in one
//! transaction: every worker, concurrent or not, acquires store locks in the
//! same sorted order, so two sweeps can never deadlock on each other. Within
//! one store, the lock is taken before its queue rows are ever read for
//! update, closing the same lock-order gap `call_repository`'s docs describe
//! for `channel_id` siblings.
//!
//! Connection and completion (`connect_queued_call`,
//! `mark_queued_call_connected`) never take the store lock: each is a single
//! guarded `UPDATE` keyed by the entry's own id, so Postgres's row lock on
//! that one row is the only synchronization needed, and it cannot
//! participate in a store-vs-row deadlock because it never also waits on a
//! second object.
//!
//! [`cleanup_expired_entries`]: CallQueueRepository::cleanup_expired_entries

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{StoreId, UserId};
use kudicall_domain::calls::port::{
    AddToQueueOutcome, AddToQueueRequest, BeginQueueConnectionOutcome, CallQueueRepository,
    CancelQueuedCallOutcome, MarkQueueConnectedOutcome, QueuePosition,
};
use kudicall_domain::calls::{CallQueueEntry, CallQueueStatus};
use kudicall_domain::error::DomainError;
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::postgres::calls::types::{self, CallQueueRow, QuestionnaireColumns};
use crate::postgres::map_sqlx;

/// Postgres-backed [`CallQueueRepository`].
pub struct PgCallQueueRepository {
    pool: PgPool,
}

impl PgCallQueueRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

/// One `call_queue_entries` row exactly as returned by the database, before any
/// domain-shape validation. Kept separate from [`CallQueueRow`] so the query
/// macro's column set is declared exactly once per query, then converted
/// through [`hydrate`] for every read path.
#[derive(Debug, Clone)]
struct RawQueueRow {
    id: Uuid,
    store_id: Uuid,
    caller_id: Uuid,
    callee_id: Option<Uuid>,
    intent_type: String,
    request_description: String,
    urgency_level: String,
    is_one_time: bool,
    location_type: Option<String>,
    frequency_type: String,
    position: i32,
    channel_id: Option<String>,
    status: String,
    created_at: DateTime<Utc>,
    expires_at: DateTime<Utc>,
    connected_at: Option<DateTime<Utc>>,
    updated_at: DateTime<Utc>,
}

/// Hydrate one raw row into a domain [`CallQueueEntry`]. `call_queue_entries` has no
/// image column — queue entries never carry the questionnaire's image list —
/// so `images` is always the empty-but-present sentinel `hydrate_queue_entry`
/// requires to treat the rest of the questionnaire as complete.
fn hydrate(raw: RawQueueRow) -> Result<CallQueueEntry, DomainError> {
    types::hydrate_queue_entry(CallQueueRow {
        id: raw.id,
        store_id: raw.store_id,
        caller_id: raw.caller_id,
        callee_id: raw.callee_id,
        questionnaire: QuestionnaireColumns {
            intent_type: Some(raw.intent_type),
            request_description: Some(raw.request_description),
            urgency_level: Some(raw.urgency_level),
            is_one_time: Some(raw.is_one_time),
            location_type: raw.location_type,
            frequency_type: Some(raw.frequency_type),
            images: Some(Vec::new()),
        },
        position: raw.position,
        channel_id: raw.channel_id,
        status: raw.status,
        created_at: raw.created_at,
        expires_at: raw.expires_at,
        connected_at: raw.connected_at,
        updated_at: raw.updated_at,
    })
}

/// Lock one store row, the serialization point for every operation that
/// changes that store's queue membership or positions. Errors with
/// [`DomainError::StoreNotFound`] rather than silently proceeding: every
/// caller of this function reaches it only for a store id that must exist
/// (either supplied directly by the caller for enqueue, or read back from an
/// existing `call_queue_entries.store_id` foreign key for cancel/cleanup).
async fn lock_store(tx: &mut Transaction<'_, Postgres>, store_id: Uuid) -> Result<(), DomainError> {
    let found = sqlx::query_scalar!(
        r#"SELECT EXISTS(SELECT 1 FROM stores WHERE id = $1 FOR UPDATE) AS "found!""#,
        store_id,
    )
    .fetch_one(&mut **tx)
    .await
    .map_err(map_sqlx)?;
    if !found {
        return Err(DomainError::StoreNotFound);
    }
    Ok(())
}

/// Restore contiguous one-based positions for every currently `Queued` row
/// of one store, preserving relative order. Callers must already hold that
/// store's lock (see [`lock_store`]).
///
/// Rows are read with `FOR UPDATE` in ascending *current* `position` order —
/// not `(created_at, id)`: entries enqueued in the same request batch, or in
/// tests driven by an injected clock, can share one `created_at` instant, at
/// which point `id` (a random UUID) is not a reliable tiebreaker and can
/// disagree with the order positions were actually assigned in. `position`
/// itself has no such tie, because the partial unique index on
/// `(store_id, position) WHERE status = 'queued'` already guarantees it is
/// distinct across every row this query returns.
///
/// Rows are updated one at a time, in that order, rather than in a single
/// multi-row `UPDATE`. A reindex only ever *shrinks* a row's position
/// (entries are removed, never inserted, by the time this runs), so updating
/// in ascending order means every row this loop has already written holds a
/// position strictly less than the one it is about to assign next, and every
/// row it has not yet reached still holds its original, larger position.
/// Neither can collide with the target value, so the unique index above
/// never sees a transient duplicate — which a single `UPDATE ... FROM`
/// touching multiple rows cannot promise, because Postgres does not
/// guarantee the order in which it applies that statement's row-by-row index
/// maintenance.
async fn reindex_active_queue(
    tx: &mut Transaction<'_, Postgres>,
    store_id: Uuid,
    now: DateTime<Utc>,
) -> Result<(), DomainError> {
    let rows = sqlx::query!(
        r#"
        SELECT id, position
        FROM call_queue_entries
        WHERE store_id = $1 AND status = 'queued'
        ORDER BY position
        FOR UPDATE
        "#,
        store_id,
    )
    .fetch_all(&mut **tx)
    .await
    .map_err(map_sqlx)?;

    for (index, row) in rows.iter().enumerate() {
        let target = i32::try_from(index + 1).map_err(|_| {
            DomainError::Storage("queue position exceeds the database range".into())
        })?;
        if row.position != target {
            sqlx::query!(
                "UPDATE call_queue_entries SET position = $2, updated_at = $3 WHERE id = $1",
                row.id,
                target,
                now,
            )
            .execute(&mut **tx)
            .await
            .map_err(map_sqlx)?;
        }
    }
    Ok(())
}

/// Expire every `call_queue_entries` row for one store still `Queued` past its
/// deadline. Callers must already hold that store's lock.
async fn expire_due_rows(
    tx: &mut Transaction<'_, Postgres>,
    store_id: Uuid,
    now: DateTime<Utc>,
) -> Result<u64, DomainError> {
    let expired = sqlx::query!(
        r#"
        UPDATE call_queue_entries
        SET status = 'expired', updated_at = $2
        WHERE store_id = $1 AND status = 'queued' AND expires_at <= $2
        "#,
        store_id,
        now,
    )
    .execute(&mut **tx)
    .await
    .map_err(map_sqlx)?
    .rows_affected();
    Ok(expired)
}

#[async_trait]
impl CallQueueRepository for PgCallQueueRepository {
    async fn are_all_recipients_busy(
        &self,
        recipient_user_ids: &[UserId],
    ) -> Result<bool, DomainError> {
        if recipient_user_ids.is_empty() {
            return Ok(false);
        }
        let ids: Vec<Uuid> = recipient_user_ids.iter().map(UserId::as_uuid).collect();
        let all_busy = sqlx::query_scalar!(
            r#"
            SELECT NOT EXISTS (
                SELECT 1 FROM unnest($1::uuid[]) AS recipient(id)
                WHERE NOT EXISTS (
                    SELECT 1 FROM call_sessions c
                    WHERE c.callee_user_id = recipient.id AND c.status IN ('ringing', 'accepted')
                )
            ) AS "all_busy!"
            "#,
            &ids,
        )
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(all_busy)
    }

    async fn add_to_queue(
        &self,
        request: &AddToQueueRequest,
    ) -> Result<AddToQueueOutcome, DomainError> {
        let store_uuid = request.store_id.as_uuid();
        let mut tx: Transaction<'_, Postgres> = self.pool.begin().await.map_err(map_sqlx)?;

        // Serializes this enqueue against every other enqueue, cancel, or
        // cleanup touching the same store.
        lock_store(&mut tx, store_uuid).await?;
        expire_due_rows(&mut tx, store_uuid, request.now).await?;
        reindex_active_queue(&mut tx, store_uuid, request.now).await?;

        let active_count = sqlx::query_scalar!(
            r#"SELECT COUNT(*) AS "count!" FROM call_queue_entries WHERE store_id = $1 AND status = 'queued'"#,
            store_uuid,
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        if active_count >= i64::from(request.max_queue_size) {
            // The expiry and reindex above are real, valid state fixes even
            // when this caller cannot join — commit them rather than
            // discarding correct work because capacity happened to be full.
            tx.commit().await.map_err(map_sqlx)?;
            return Ok(AddToQueueOutcome::Full);
        }

        let position_value = active_count + 1;
        let position = i32::try_from(position_value).map_err(|_| {
            DomainError::Storage("queue position exceeds the database range".into())
        })?;
        let id = Uuid::new_v4();
        let location_type = request.request.location_type.map(types::encode_location);

        sqlx::query!(
            r#"
            INSERT INTO call_queue_entries (
                id, store_id, caller_id, callee_id, intent_type, request_description,
                urgency_level, is_one_time, location_type, frequency_type, position,
                channel_id, status, created_at, expires_at, connected_at, updated_at
            ) VALUES (
                $1, $2, $3, NULL, $4, $5, $6, $7, $8, $9, $10, NULL, 'queued', $11, $12, NULL, $11
            )
            "#,
            id,
            store_uuid,
            request.caller_id.as_uuid(),
            types::encode_intent(request.request.intent_type),
            request.request.request_description,
            types::encode_urgency(request.request.urgency_level),
            request.request.is_one_time,
            location_type,
            types::encode_frequency(request.request.frequency_type),
            position,
            request.now,
            request.expires_at,
        )
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        tx.commit().await.map_err(map_sqlx)?;

        let position = types::positive_position(position, "queue position")?;
        Ok(AddToQueueOutcome::Added {
            entry: CallQueueEntry::new(
                id,
                request.store_id,
                request.caller_id,
                request.request.clone(),
                position,
                request.expires_at,
                request.now,
            ),
        })
    }

    async fn get_next_queued_call(
        &self,
        store_id: StoreId,
        now: DateTime<Utc>,
    ) -> Result<Option<CallQueueEntry>, DomainError> {
        let row = sqlx::query_as!(
            RawQueueRow,
            r#"
            SELECT
                id, store_id, caller_id, callee_id, intent_type, request_description,
                urgency_level, is_one_time, location_type, frequency_type, position,
                channel_id, status, created_at, expires_at, connected_at, updated_at
            FROM call_queue_entries
            WHERE store_id = $1 AND status = 'queued' AND expires_at > $2
            ORDER BY position ASC
            LIMIT 1
            "#,
            store_id.as_uuid(),
            now,
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;
        row.map(hydrate).transpose()
    }

    async fn connect_queued_call(
        &self,
        queue_id: Uuid,
        callee_id: UserId,
        channel_id: &str,
        now: DateTime<Utc>,
    ) -> Result<BeginQueueConnectionOutcome, DomainError> {
        let mut tx: Transaction<'_, Postgres> = self.pool.begin().await.map_err(map_sqlx)?;
        let row = sqlx::query_as!(
            RawQueueRow,
            r#"
            SELECT
                id, store_id, caller_id, callee_id, intent_type, request_description,
                urgency_level, is_one_time, location_type, frequency_type, position,
                channel_id, status, created_at, expires_at, connected_at, updated_at
            FROM call_queue_entries
            WHERE id = $1
            FOR UPDATE
            "#,
            queue_id,
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        let Some(row) = row else {
            return Ok(BeginQueueConnectionOutcome::NotFound);
        };

        let status = types::decode_queue_status(&row.status)?;
        if status != CallQueueStatus::Queued {
            return Ok(BeginQueueConnectionOutcome::AlreadyResolved { status });
        }

        if row.expires_at <= now {
            sqlx::query!(
                "UPDATE call_queue_entries SET status = 'expired', updated_at = $2 WHERE id = $1",
                queue_id,
                now,
            )
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;
            tx.commit().await.map_err(map_sqlx)?;

            let mut expired = row;
            expired.status = "expired".to_string();
            expired.updated_at = now;
            return Ok(BeginQueueConnectionOutcome::Expired {
                entry: hydrate(expired)?,
            });
        }

        sqlx::query!(
            r#"
            UPDATE call_queue_entries
            SET status = 'connecting', callee_id = $2, channel_id = $3, updated_at = $4
            WHERE id = $1
            "#,
            queue_id,
            callee_id.as_uuid(),
            channel_id,
            now,
        )
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        tx.commit().await.map_err(map_sqlx)?;

        let mut connecting = row;
        connecting.status = "connecting".to_string();
        connecting.callee_id = Some(callee_id.as_uuid());
        connecting.channel_id = Some(channel_id.to_string());
        connecting.updated_at = now;
        Ok(BeginQueueConnectionOutcome::Connecting {
            entry: hydrate(connecting)?,
        })
    }

    async fn mark_queued_call_connected(
        &self,
        queue_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<MarkQueueConnectedOutcome, DomainError> {
        let mut tx: Transaction<'_, Postgres> = self.pool.begin().await.map_err(map_sqlx)?;
        let row = sqlx::query_as!(
            RawQueueRow,
            r#"
            SELECT
                id, store_id, caller_id, callee_id, intent_type, request_description,
                urgency_level, is_one_time, location_type, frequency_type, position,
                channel_id, status, created_at, expires_at, connected_at, updated_at
            FROM call_queue_entries
            WHERE id = $1
            FOR UPDATE
            "#,
            queue_id,
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        let Some(row) = row else {
            return Ok(MarkQueueConnectedOutcome::NotFound);
        };

        let status = types::decode_queue_status(&row.status)?;
        match status {
            CallQueueStatus::Connected => Ok(MarkQueueConnectedOutcome::AlreadyConnected {
                entry: hydrate(row)?,
            }),
            CallQueueStatus::Connecting => {
                sqlx::query!(
                    r#"
                    UPDATE call_queue_entries
                    SET status = 'connected', connected_at = $2, updated_at = $2
                    WHERE id = $1
                    "#,
                    queue_id,
                    now,
                )
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx)?;
                tx.commit().await.map_err(map_sqlx)?;

                let mut connected = row;
                connected.status = "connected".to_string();
                connected.connected_at = Some(now);
                connected.updated_at = now;
                Ok(MarkQueueConnectedOutcome::Connected {
                    entry: hydrate(connected)?,
                })
            }
            other => Ok(MarkQueueConnectedOutcome::AlreadyResolved { status: other }),
        }
    }

    async fn cancel_queued_call(
        &self,
        queue_id: Uuid,
        caller_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<CancelQueuedCallOutcome, DomainError> {
        let mut tx: Transaction<'_, Postgres> = self.pool.begin().await.map_err(map_sqlx)?;

        // Unlocked lookup only to learn which store must be locked first —
        // no decision is made from it. Locking the store before the entry
        // itself keeps this method's lock order identical to `add_to_queue`
        // and `cleanup_expired_entries` (store, then its queue rows), which
        // is what rules out a store-vs-row deadlock between them.
        let store_id = sqlx::query_scalar!(
            "SELECT store_id FROM call_queue_entries WHERE id = $1",
            queue_id,
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        let Some(store_id) = store_id else {
            return Ok(CancelQueuedCallOutcome::NotFound);
        };
        lock_store(&mut tx, store_id).await?;

        let row = sqlx::query_as!(
            RawQueueRow,
            r#"
            SELECT
                id, store_id, caller_id, callee_id, intent_type, request_description,
                urgency_level, is_one_time, location_type, frequency_type, position,
                channel_id, status, created_at, expires_at, connected_at, updated_at
            FROM call_queue_entries
            WHERE id = $1
            FOR UPDATE
            "#,
            queue_id,
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        // Defensive: `call_queue_entries` rows are never deleted, so the row found by
        // the unlocked lookup above must still be here.
        let Some(row) = row else {
            return Ok(CancelQueuedCallOutcome::NotFound);
        };

        if row.caller_id != caller_id.as_uuid() {
            return Ok(CancelQueuedCallOutcome::NotAuthorized);
        }

        let status = types::decode_queue_status(&row.status)?;
        if status != CallQueueStatus::Queued {
            return Ok(CancelQueuedCallOutcome::AlreadyResolved { status });
        }

        sqlx::query!(
            "UPDATE call_queue_entries SET status = 'cancelled', updated_at = $2 WHERE id = $1",
            queue_id,
            now,
        )
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        reindex_active_queue(&mut tx, store_id, now).await?;
        tx.commit().await.map_err(map_sqlx)?;

        let mut cancelled = row;
        cancelled.status = "cancelled".to_string();
        cancelled.updated_at = now;
        Ok(CancelQueuedCallOutcome::Cancelled {
            entry: hydrate(cancelled)?,
        })
    }

    async fn get_queue_position(
        &self,
        queue_id: Uuid,
    ) -> Result<Option<QueuePosition>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT
                q.position AS "position!",
                (
                    SELECT COUNT(*) FROM call_queue_entries c
                    WHERE c.store_id = q.store_id AND c.status = 'queued'
                ) AS "total!"
            FROM call_queue_entries q
            WHERE q.id = $1 AND q.status = 'queued'
            "#,
            queue_id,
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;
        let Some(row) = row else {
            return Ok(None);
        };

        let position = types::positive_position(row.position, "queue position")?;
        let total = i32::try_from(row.total)
            .map_err(|_| DomainError::Storage("queue total exceeds the database range".into()))?;
        let total_in_queue = types::positive_position(total, "queue total")?;
        Ok(Some(QueuePosition {
            position,
            total_in_queue,
        }))
    }

    async fn cleanup_expired_entries(&self, now: DateTime<Utc>) -> Result<u64, DomainError> {
        let store_ids: Vec<Uuid> = sqlx::query_scalar!(
            r#"
            SELECT DISTINCT store_id FROM call_queue_entries
            WHERE status = 'queued' AND expires_at <= $1
            "#,
            now,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        if store_ids.is_empty() {
            return Ok(0);
        }

        // Canonical lock ordering: every concurrent cleanup sweep locks
        // affected stores in this same sorted order, so two sweeps racing
        // over overlapping stores block on each other rather than deadlock.
        let mut ordered = store_ids;
        ordered.sort();
        ordered.dedup();

        let mut tx: Transaction<'_, Postgres> = self.pool.begin().await.map_err(map_sqlx)?;
        let mut total_expired = 0_u64;
        for store_id in ordered {
            lock_store(&mut tx, store_id).await?;
            // A concurrent enqueue/cancel may have already expired and
            // reindexed this store's due rows before this sweep acquired the
            // lock, in which case this iteration expires nothing further —
            // safe, idempotent no-op, not a corrupted count.
            total_expired += expire_due_rows(&mut tx, store_id, now).await?;
            reindex_active_queue(&mut tx, store_id, now).await?;
        }
        tx.commit().await.map_err(map_sqlx)?;
        Ok(total_expired)
    }
}

#[cfg(test)]
#[path = "tests/call_queue_repository.rs"]
mod tests;

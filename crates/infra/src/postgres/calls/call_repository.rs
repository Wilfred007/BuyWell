//! `PgCallRepository`: the Postgres adapter for the `call_sessions` table.
//!
//! Accept, decline, and termination each run inside one transaction that
//! locks every row sharing a `channel_id`, ordered by `id` (this crate's
//! canonical lock order). Legacy's `mark_accepted`
//! (`crates/legacy/src/services/call/control.rs:162-204`) reaches the same
//! outcome with two unlocked, non-transactional statements plus a
//! best-effort follow-up read; holding the row locks for the whole decision
//! removes the race window between "did my scoped UPDATE win" and "who won
//! instead" that the legacy version tolerates.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{CallId, UserId};
use kudicall_domain::calls::port::{
    AcceptAttemptOutcome, CallRepository, DeclineAttemptOutcome, QuestionnaireUpdateOutcome,
    TerminateChannelOutcome,
};
use kudicall_domain::calls::{BulkDispatchState, Call, CallStatus, Questionnaire};
use kudicall_domain::error::DomainError;
use serde_json::Value;
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::postgres::calls::types::{self, CallRow, DispatchColumns, QuestionnaireColumns};
use crate::postgres::map_sqlx;

/// Postgres-backed [`CallRepository`].
pub struct PgCallRepository {
    pool: PgPool,
}

impl PgCallRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

/// One `call_sessions` row exactly as returned by the database, before any
/// domain-shape validation. Kept separate from [`CallRow`] so the query
/// macro's column set is declared exactly once per query, then converted
/// through [`hydrate`] for every read path.
#[derive(Debug, Clone)]
struct RawCallRow {
    id: Uuid,
    caller_id: Uuid,
    dispatch_kind: String,
    callee_user_id: Option<Uuid>,
    store_id: Option<Uuid>,
    category_id: Option<i32>,
    keyword_id: Option<Uuid>,
    dispatch_queue: Option<Value>,
    current_attempt_index: Option<i32>,
    call_type: String,
    channel_id: String,
    status: String,
    intent_type: Option<String>,
    request_description: Option<String>,
    urgency_level: Option<String>,
    is_one_time: Option<bool>,
    location_type: Option<String>,
    frequency_type: Option<String>,
    request_images: Option<Vec<String>>,
    accepted_at: Option<DateTime<Utc>>,
    declined_at: Option<DateTime<Utc>>,
    decline_reason: Option<String>,
    other_reason: Option<String>,
    ended_at: Option<DateTime<Utc>>,
    ended_by: Option<Uuid>,
    duration_seconds: Option<i32>,
    terminal_reason: Option<String>,
    created_at: DateTime<Utc>,
}

/// Hydrate one raw row into a domain [`Call`], enforcing every cross-column
/// invariant [`types::hydrate_call`] knows about.
fn hydrate(raw: RawCallRow) -> Result<Call, DomainError> {
    types::hydrate_call(CallRow {
        id: raw.id,
        caller_id: raw.caller_id,
        dispatch: DispatchColumns {
            kind: raw.dispatch_kind,
            callee_user_id: raw.callee_user_id,
            store_id: raw.store_id,
            category_id: raw.category_id,
            keyword_id: raw.keyword_id,
            dispatch_queue: raw.dispatch_queue,
            current_attempt_index: raw.current_attempt_index,
        },
        call_type: raw.call_type,
        channel_id: raw.channel_id,
        status: raw.status,
        questionnaire: QuestionnaireColumns {
            intent_type: raw.intent_type,
            request_description: raw.request_description,
            urgency_level: raw.urgency_level,
            is_one_time: raw.is_one_time,
            location_type: raw.location_type,
            frequency_type: raw.frequency_type,
            images: raw.request_images,
        },
        accepted_at: raw.accepted_at,
        declined_at: raw.declined_at,
        decline_reason: raw.decline_reason,
        other_reason: raw.other_reason,
        ended_at: raw.ended_at,
        ended_by: raw.ended_by,
        duration_seconds: raw.duration_seconds,
        terminal_reason: raw.terminal_reason,
        created_at: raw.created_at,
    })
}

/// When a row's status made it terminal, per that row alone. `None` while
/// the row is still `ringing` or `accepted`.
fn row_terminal_at(row: &RawCallRow) -> Option<DateTime<Utc>> {
    match row.status.as_str() {
        "declined" => row.declined_at,
        "missed" | "ended" => row.ended_at,
        _ => None,
    }
}

/// Insert one call row against any executor (a bare pool for [`create`], or
/// an open transaction for [`create_batch`]'s all-or-nothing insert).
///
/// [`create`]: CallRepository::create
/// [`create_batch`]: CallRepository::create_batch
async fn insert_call<'e, E>(executor: E, call: &Call) -> Result<(), DomainError>
where
    E: sqlx::Executor<'e, Database = Postgres>,
{
    let dispatch = types::encode_dispatch(&call.dispatch)?;
    let questionnaire = QuestionnaireColumns::from_questionnaire(call.questionnaire.as_ref());

    sqlx::query!(
        r#"
        INSERT INTO call_sessions (
            id, caller_id, dispatch_kind, callee_user_id, store_id, category_id, keyword_id,
            dispatch_queue, current_attempt_index, call_type, channel_id, status,
            intent_type, request_description, urgency_level, is_one_time, location_type,
            frequency_type, request_images,
            accepted_at, declined_at, decline_reason, other_reason,
            ended_at, ended_by, duration_seconds, terminal_reason, created_at
        ) VALUES (
            $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19,
            $20, $21, $22, $23, $24, $25, $26, $27, $28
        )
        "#,
        call.id.as_uuid(),
        call.caller_id.as_uuid(),
        dispatch.kind,
        dispatch.callee_user_id,
        dispatch.store_id,
        dispatch.category_id,
        dispatch.keyword_id,
        dispatch.dispatch_queue,
        dispatch.current_attempt_index,
        types::encode_call_type(call.call_type),
        call.channel_id,
        types::encode_call_status(call.status),
        questionnaire.intent_type,
        questionnaire.request_description,
        questionnaire.urgency_level,
        questionnaire.is_one_time,
        questionnaire.location_type,
        questionnaire.frequency_type,
        questionnaire.images.as_deref(),
        call.accepted_at,
        call.declined_at,
        call.decline_reason,
        call.other_reason,
        call.ended_at,
        call.ended_by.map(|id| id.as_uuid()),
        call.duration_seconds,
        call.terminal_reason.map(types::encode_terminal_reason),
        call.created_at,
    )
    .execute(executor)
    .await
    .map_err(map_sqlx)?;
    Ok(())
}

/// Lock and fetch every row sharing `channel_id`, ordered by `id` (this
/// crate's canonical lock order for multi-row locking).
async fn fetch_channel_rows_for_update<'e, E>(
    executor: E,
    channel_id: &str,
) -> Result<Vec<RawCallRow>, DomainError>
where
    E: sqlx::Executor<'e, Database = Postgres>,
{
    sqlx::query_as!(
        RawCallRow,
        r#"
        SELECT
            id, caller_id, dispatch_kind, callee_user_id, store_id, category_id, keyword_id,
            dispatch_queue, current_attempt_index, call_type, channel_id, status,
            intent_type, request_description, urgency_level, is_one_time, location_type,
            frequency_type, request_images, accepted_at, declined_at, decline_reason,
            other_reason, ended_at, ended_by, duration_seconds, terminal_reason, created_at
        FROM call_sessions
        WHERE channel_id = $1
        ORDER BY id
        FOR UPDATE
        "#,
        channel_id,
    )
    .fetch_all(executor)
    .await
    .map_err(map_sqlx)
}

#[async_trait]
impl CallRepository for PgCallRepository {
    async fn create(&self, call: &Call) -> Result<(), DomainError> {
        insert_call(&self.pool, call).await
    }

    async fn create_batch(&self, call_sessions: &[Call]) -> Result<(), DomainError> {
        if call_sessions.is_empty() {
            return Ok(());
        }
        let mut tx: Transaction<'_, Postgres> = self.pool.begin().await.map_err(map_sqlx)?;
        for call in call_sessions {
            insert_call(&mut *tx, call).await?;
        }
        tx.commit().await.map_err(map_sqlx)?;
        Ok(())
    }

    async fn find_by_channel_id(&self, channel_id: &str) -> Result<Vec<Call>, DomainError> {
        let rows = sqlx::query_as!(
            RawCallRow,
            r#"
            SELECT
                id, caller_id, dispatch_kind, callee_user_id, store_id, category_id, keyword_id,
                dispatch_queue, current_attempt_index, call_type, channel_id, status,
                intent_type, request_description, urgency_level, is_one_time, location_type,
                frequency_type, request_images, accepted_at, declined_at, decline_reason,
                other_reason, ended_at, ended_by, duration_seconds, terminal_reason, created_at
            FROM call_sessions
            WHERE channel_id = $1
            ORDER BY id
            "#,
            channel_id,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        rows.into_iter().map(hydrate).collect()
    }

    async fn find_by_id(&self, id: CallId) -> Result<Option<Call>, DomainError> {
        let row = sqlx::query_as!(
            RawCallRow,
            r#"
            SELECT
                id, caller_id, dispatch_kind, callee_user_id, store_id, category_id, keyword_id,
                dispatch_queue, current_attempt_index, call_type, channel_id, status,
                intent_type, request_description, urgency_level, is_one_time, location_type,
                frequency_type, request_images, accepted_at, declined_at, decline_reason,
                other_reason, ended_at, ended_by, duration_seconds, terminal_reason, created_at
            FROM call_sessions
            WHERE id = $1
            "#,
            id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;
        row.map(hydrate).transpose()
    }

    async fn resolve_channel_id(&self, id: &str) -> Result<Option<String>, DomainError> {
        let call_id = Uuid::parse_str(id).ok();
        let row = sqlx::query!(
            r#"
            SELECT channel_id
            FROM call_sessions
            WHERE ($1::uuid IS NOT NULL AND id = $1) OR channel_id = $2
            LIMIT 1
            "#,
            call_id,
            id,
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(row.map(|row| row.channel_id))
    }

    async fn try_accept(
        &self,
        channel_id: &str,
        callee_user_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<AcceptAttemptOutcome, DomainError> {
        let mut tx: Transaction<'_, Postgres> = self.pool.begin().await.map_err(map_sqlx)?;
        let rows = fetch_channel_rows_for_update(&mut *tx, channel_id).await?;

        let callee_uuid = callee_user_id.as_uuid();
        let Some(own) = rows
            .iter()
            .find(|row| row.callee_user_id == Some(callee_uuid))
        else {
            return Ok(AcceptAttemptOutcome::NotFound);
        };

        match types::decode_call_status(&own.status)? {
            CallStatus::Accepted => {
                return Ok(AcceptAttemptOutcome::AlreadyAcceptedBySelf {
                    call: hydrate(own.clone())?,
                });
            }
            CallStatus::Declined | CallStatus::Missed | CallStatus::Ended => {
                return Ok(AcceptAttemptOutcome::Terminal {
                    call: hydrate(own.clone())?,
                });
            }
            CallStatus::Ringing => {}
        }

        // Defensive only: because accepting a row and dismissing its ringing
        // siblings commit in the same transaction below, a caller who
        // reaches this point after another accept has already committed
        // always finds its *own* row already `Missed` (the `Terminal` branch
        // above), never `Ringing` next to an `Accepted` sibling — this
        // adapter closes the window legacy's two-statement, unlocked
        // `mark_accepted` leaves open, where `LostRace` is a real, common
        // outcome. This branch only guards a future regression (e.g. a bug
        // that narrows the dismissal `UPDATE` below to miss a sibling).
        if let Some(winner) = rows
            .iter()
            .find(|row| row.id != own.id && row.status == "accepted")
        {
            let accepted_by = winner
                .callee_user_id
                .map(UserId::from_uuid)
                .ok_or_else(|| DomainError::Storage("accepted call row has no callee".into()))?;
            return Ok(AcceptAttemptOutcome::LostRace { accepted_by });
        }

        sqlx::query!(
            "UPDATE call_sessions SET status = 'accepted', accepted_at = $2 WHERE id = $1",
            own.id,
            now,
        )
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        sqlx::query!(
            r#"
            UPDATE call_sessions SET status = 'missed', ended_at = $2
            WHERE channel_id = $1 AND id != $3 AND status = 'ringing'
            "#,
            channel_id,
            now,
            own.id,
        )
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        tx.commit().await.map_err(map_sqlx)?;

        let mut accepted = own.clone();
        accepted.status = "accepted".to_string();
        accepted.accepted_at = Some(now);
        Ok(AcceptAttemptOutcome::Won {
            call: hydrate(accepted)?,
        })
    }

    async fn try_decline(
        &self,
        channel_id: &str,
        callee_user_id: UserId,
        reason: Option<String>,
        other_reason: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<DeclineAttemptOutcome, DomainError> {
        let mut tx: Transaction<'_, Postgres> = self.pool.begin().await.map_err(map_sqlx)?;
        let rows = fetch_channel_rows_for_update(&mut *tx, channel_id).await?;

        let callee_uuid = callee_user_id.as_uuid();
        let Some(own) = rows
            .iter()
            .find(|row| row.callee_user_id == Some(callee_uuid))
        else {
            return Ok(DeclineAttemptOutcome::NotFound);
        };

        match types::decode_call_status(&own.status)? {
            CallStatus::Accepted => {
                return Ok(DeclineAttemptOutcome::Accepted {
                    call: hydrate(own.clone())?,
                });
            }
            CallStatus::Declined | CallStatus::Missed | CallStatus::Ended => {
                return Ok(DeclineAttemptOutcome::Terminal {
                    call: hydrate(own.clone())?,
                });
            }
            CallStatus::Ringing => {}
        }

        // Defensive only, for the same reason as `try_accept`'s equivalent
        // branch: an already-committed accept always dismissed every other
        // ringing sibling atomically, so this row would already be
        // `Missed` (the `Terminal` branch above) rather than reaching here.
        if let Some(winner) = rows
            .iter()
            .find(|row| row.id != own.id && row.status == "accepted")
        {
            let accepted_by = winner
                .callee_user_id
                .map(UserId::from_uuid)
                .ok_or_else(|| DomainError::Storage("accepted call row has no callee".into()))?;
            return Ok(DeclineAttemptOutcome::LostRace { accepted_by });
        }

        sqlx::query!(
            r#"
            UPDATE call_sessions
            SET status = 'declined', declined_at = $2, decline_reason = $3, other_reason = $4
            WHERE id = $1
            "#,
            own.id,
            now,
            reason,
            other_reason,
        )
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        tx.commit().await.map_err(map_sqlx)?;

        // No sibling is `accepted` (ruled out above) and no sibling remains
        // `ringing` means every recipient has now settled — this row's own
        // decline just made it so, or it always was (a `Direct` call has no
        // siblings at all).
        let all_declined = !rows
            .iter()
            .any(|row| row.id != own.id && row.status == "ringing");

        Ok(DeclineAttemptOutcome::Declined { all_declined })
    }

    async fn terminate_channel(
        &self,
        channel_id: &str,
        ended_by: UserId,
        now: DateTime<Utc>,
    ) -> Result<TerminateChannelOutcome, DomainError> {
        let mut tx: Transaction<'_, Postgres> = self.pool.begin().await.map_err(map_sqlx)?;
        let rows = fetch_channel_rows_for_update(&mut *tx, channel_id).await?;

        if rows.is_empty() {
            return Ok(TerminateChannelOutcome::NotFound);
        }

        if let Some(accepted) = rows.iter().find(|row| row.status == "accepted") {
            let accepted_at = accepted.accepted_at.ok_or_else(|| {
                DomainError::Storage("accepted call row has no accepted_at".into())
            })?;
            let duration_seconds =
                i32::try_from((now - accepted_at).num_seconds()).map_err(|_| {
                    DomainError::Storage("call duration exceeds the database range".into())
                })?;

            sqlx::query!(
                r#"
                UPDATE call_sessions
                SET status = 'ended', ended_at = $2, ended_by = $3, duration_seconds = $4
                WHERE id = $1
                "#,
                accepted.id,
                now,
                ended_by.as_uuid(),
                duration_seconds,
            )
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;

            tx.commit().await.map_err(map_sqlx)?;

            return Ok(TerminateChannelOutcome::Terminated {
                status: CallStatus::Ended,
                accepted_at: Some(accepted_at),
                ended_at: now,
                duration_seconds: Some(duration_seconds),
            });
        }

        if rows.iter().any(|row| row.status == "ringing") {
            sqlx::query!(
                "UPDATE call_sessions SET status = 'missed', ended_at = $2 WHERE channel_id = $1 AND status = 'ringing'",
                channel_id,
                now,
            )
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;

            tx.commit().await.map_err(map_sqlx)?;

            return Ok(TerminateChannelOutcome::Terminated {
                status: CallStatus::Missed,
                accepted_at: None,
                ended_at: now,
                duration_seconds: None,
            });
        }

        // Every row was already terminal: a fully-declined fan-out never hit
        // `ringing`/`accepted` at all, or a prior `terminate_channel` call
        // already resolved this channel (idempotent re-call).
        let ended_row = rows.iter().find(|row| row.status == "ended");
        let status = if ended_row.is_some() {
            CallStatus::Ended
        } else if rows.iter().any(|row| row.status == "missed") {
            CallStatus::Missed
        } else {
            CallStatus::Declined
        };
        let accepted_at = ended_row.and_then(|row| row.accepted_at);
        let duration_seconds = ended_row.and_then(|row| row.duration_seconds);
        let ended_at = rows.iter().filter_map(row_terminal_at).max();

        Ok(TerminateChannelOutcome::AlreadyTerminal {
            status,
            accepted_at,
            ended_at,
            duration_seconds,
        })
    }

    async fn save_bulk_dispatch_state(
        &self,
        call_id: CallId,
        state: &BulkDispatchState,
    ) -> Result<(), DomainError> {
        let dispatch_queue = types::encode_bulk_queue(state)?;
        let current_attempt_index =
            types::u32_to_i32(state.current_attempt_index, "bulk attempt index")?;

        let updated = sqlx::query!(
            r#"
            UPDATE call_sessions
            SET dispatch_queue = $2, current_attempt_index = $3
            WHERE id = $1 AND dispatch_kind = 'bulk'
            "#,
            call_id.as_uuid(),
            dispatch_queue,
            current_attempt_index,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?
        .rows_affected();

        if updated == 0 {
            return Err(DomainError::CallNotFound);
        }
        Ok(())
    }

    async fn update_questionnaire(
        &self,
        channel_id: &str,
        caller_id: UserId,
        questionnaire: &Questionnaire,
    ) -> Result<QuestionnaireUpdateOutcome, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;
        let rows = fetch_channel_rows_for_update(&mut *tx, channel_id).await?;
        let calls = rows
            .into_iter()
            .map(hydrate)
            .collect::<Result<Vec<_>, _>>()?;
        let outcome = QuestionnaireUpdateOutcome::from_locked_calls(&calls, caller_id);
        if !matches!(outcome, QuestionnaireUpdateOutcome::Updated { .. }) {
            tx.commit().await.map_err(map_sqlx)?;
            return Ok(outcome);
        }
        let columns = QuestionnaireColumns::from_questionnaire(Some(questionnaire));

        sqlx::query!(
            r#"
            UPDATE call_sessions SET
                intent_type = $2, request_description = $3, urgency_level = $4,
                is_one_time = $5, location_type = $6, frequency_type = $7, request_images = $8
            WHERE channel_id = $1
            "#,
            channel_id,
            columns.intent_type,
            columns.request_description,
            columns.urgency_level,
            columns.is_one_time,
            columns.location_type,
            columns.frequency_type,
            columns.images.as_deref(),
        )
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        tx.commit().await.map_err(map_sqlx)?;
        Ok(outcome)
    }

    async fn list_history_for_user(
        &self,
        user_id: UserId,
        limit: u32,
    ) -> Result<Vec<Call>, DomainError> {
        let limit = i64::from(limit);
        let rows = sqlx::query_as!(
            RawCallRow,
            r#"
            SELECT
                id, caller_id, dispatch_kind, callee_user_id, store_id, category_id, keyword_id,
                dispatch_queue, current_attempt_index, call_type, channel_id, status,
                intent_type, request_description, urgency_level, is_one_time, location_type,
                frequency_type, request_images, accepted_at, declined_at, decline_reason,
                other_reason, ended_at, ended_by, duration_seconds, terminal_reason, created_at
            FROM call_sessions
            WHERE caller_id = $1 OR callee_user_id = $1
            ORDER BY created_at DESC, id DESC
            LIMIT $2
            "#,
            user_id.as_uuid(),
            limit,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        rows.into_iter().map(hydrate).collect()
    }
}

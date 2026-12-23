//! PostgreSQL persistence for routed-call sessions and their owned queue.
//!
//! Every transition locks the session before locking its attempts in
//! `(position, id)` order. Keeping that order for accept, decline, review,
//! and timeout prevents those competing paths from deadlocking or deciding
//! from different snapshots.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{UserId, VendorQueueAttemptId};
use kudicall_domain::calls::port::{
    AcceptAttemptWriteOutcome, AdvanceDispatchWriteOutcome, ReviewAttemptWriteOutcome,
    RoutingSessionRepository, StartDispatchWriteOutcome,
};
use kudicall_domain::calls::{
    BulkTarget, Questionnaire, RoutingSession, RoutingSessionStatus, TerminalReason,
    VendorQueueStatus,
};
use kudicall_domain::error::DomainError;
use rust_decimal::Decimal;
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

use crate::postgres::calls::types::{
    self, QuestionnaireColumns, RoutingSessionRow, VendorQueueAttemptRow,
};
use crate::postgres::map_sqlx;

/// PostgreSQL-backed [`RoutingSessionRepository`].
pub struct PgRoutingSessionRepository {
    pool: PgPool,
}

impl PgRoutingSessionRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct RawSessionRow {
    id: Uuid,
    customer_id: Uuid,
    channel_id: Option<String>,
    batch_id: Uuid,
    target_kind: String,
    category_id: Option<i32>,
    keyword_id: Option<Uuid>,
    status: String,
    current_vendor_position: i32,
    intent_type: Option<String>,
    request_description: Option<String>,
    urgency_level: Option<String>,
    is_one_time: Option<bool>,
    location_type: Option<String>,
    frequency_type: Option<String>,
    request_images: Option<Vec<String>>,
    revision: i32,
    questionnaire_revision: i32,
    accepted_attempt_id: Option<Uuid>,
    terminal_reason: Option<String>,
    call_type: String,
    expires_at: DateTime<Utc>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    finished_at: Option<DateTime<Utc>>,
}

impl RawSessionRow {
    fn into_codec_row(self) -> RoutingSessionRow {
        RoutingSessionRow {
            id: self.id,
            customer_id: self.customer_id,
            channel_id: self.channel_id,
            batch_id: self.batch_id,
            target_kind: self.target_kind,
            category_id: self.category_id,
            keyword_id: self.keyword_id,
            status: self.status,
            current_vendor_position: self.current_vendor_position,
            questionnaire: QuestionnaireColumns {
                intent_type: self.intent_type,
                request_description: self.request_description,
                urgency_level: self.urgency_level,
                is_one_time: self.is_one_time,
                location_type: self.location_type,
                frequency_type: self.frequency_type,
                images: self.request_images,
            },
            revision: self.revision,
            questionnaire_revision: self.questionnaire_revision,
            accepted_attempt_id: self.accepted_attempt_id,
            terminal_reason: self.terminal_reason,
            call_type: self.call_type,
            expires_at: self.expires_at,
            created_at: self.created_at,
            updated_at: self.updated_at,
            finished_at: self.finished_at,
        }
    }
}

#[derive(Debug, Clone, sqlx::FromRow)]
struct RawAttemptRow {
    id: Uuid,
    store_id: Uuid,
    position: i32,
    status: String,
    rating_score: Option<Decimal>,
    distance_km: Option<Decimal>,
    response_rate: Option<Decimal>,
    ring_started_at: Option<DateTime<Utc>>,
    ring_ended_at: Option<DateTime<Utc>>,
    timeout_expires_at: Option<DateTime<Utc>>,
    snapshot_name: Option<String>,
    snapshot_image_url: Option<String>,
    accepted_by_user_id: Option<Uuid>,
    reason: Option<String>,
}

impl RawAttemptRow {
    fn into_codec_row(self) -> VendorQueueAttemptRow {
        VendorQueueAttemptRow {
            id: self.id,
            store_id: self.store_id,
            position: self.position,
            status: self.status,
            rating_score: self.rating_score,
            distance_km: self.distance_km,
            response_rate: self.response_rate,
            ring_started_at: self.ring_started_at,
            ring_ended_at: self.ring_ended_at,
            timeout_expires_at: self.timeout_expires_at,
            snapshot_name: self.snapshot_name,
            snapshot_image_url: self.snapshot_image_url,
            accepted_by_user_id: self.accepted_by_user_id,
            reason: self.reason,
        }
    }
}

fn storage(detail: &str) -> DomainError {
    DomainError::Storage(detail.to_string())
}

fn hydrate(
    session: RawSessionRow,
    attempts: Vec<RawAttemptRow>,
) -> Result<RoutingSession, DomainError> {
    let aggregate = types::hydrate_routing_session(
        session.into_codec_row(),
        attempts
            .into_iter()
            .map(RawAttemptRow::into_codec_row)
            .collect(),
    )?;
    validate_aggregate(&aggregate)?;
    Ok(aggregate)
}

fn validate_aggregate(session: &RoutingSession) -> Result<(), DomainError> {
    let mut ordered = session.attempts.iter().collect::<Vec<_>>();
    ordered.sort_by_key(|attempt| (attempt.position, attempt.id));
    if ordered
        .iter()
        .enumerate()
        .any(|(position, attempt)| usize::try_from(attempt.position) != Ok(position))
    {
        return Err(storage("routing attempts are not contiguous"));
    }

    let active = ordered
        .iter()
        .filter(|attempt| {
            matches!(
                attempt.status,
                VendorQueueStatus::Ringing | VendorQueueStatus::Reviewing
            )
        })
        .collect::<Vec<_>>();
    if active.len() > 1 {
        return Err(storage("routing session has more than one active attempt"));
    }

    match session.status {
        RoutingSessionStatus::Previewed => {
            if session.current_vendor_position != 0
                || ordered
                    .iter()
                    .any(|attempt| attempt.status != VendorQueueStatus::Pending)
            {
                return Err(storage("previewed routing session has a settled attempt"));
            }
        }
        RoutingSessionStatus::Ringing | RoutingSessionStatus::Reviewing => {
            let Some(attempt) = active.first() else {
                return Err(storage("active routing session has no active attempt"));
            };
            let expected = if session.status == RoutingSessionStatus::Ringing {
                VendorQueueStatus::Ringing
            } else {
                VendorQueueStatus::Reviewing
            };
            if attempt.status != expected || attempt.position != session.current_vendor_position {
                return Err(storage("routing session and active attempt disagree"));
            }
            if ordered.iter().any(|candidate| {
                if candidate.position < attempt.position {
                    !matches!(
                        candidate.status,
                        VendorQueueStatus::Rejected | VendorQueueStatus::Timeout
                    )
                } else if candidate.position > attempt.position {
                    candidate.status != VendorQueueStatus::Pending
                } else {
                    false
                }
            }) {
                return Err(storage("active routing queue is out of sequence"));
            }
        }
        RoutingSessionStatus::Connected => {
            if !active.is_empty() {
                return Err(storage("terminal routing session has an active attempt"));
            }
            let accepted = ordered
                .iter()
                .find(|attempt| attempt.status == VendorQueueStatus::Accepted)
                .ok_or_else(|| storage("connected routing session has no accepted attempt"))?;
            if accepted.position != session.current_vendor_position
                || ordered.iter().any(|candidate| {
                    if candidate.position < accepted.position {
                        !matches!(
                            candidate.status,
                            VendorQueueStatus::Rejected | VendorQueueStatus::Timeout
                        )
                    } else if candidate.position > accepted.position {
                        candidate.status != VendorQueueStatus::Skipped
                    } else {
                        false
                    }
                })
            {
                return Err(storage("connected routing queue is out of sequence"));
            }
        }
        RoutingSessionStatus::Exhausted => {
            if !active.is_empty()
                || ordered.iter().any(|attempt| {
                    !matches!(
                        attempt.status,
                        VendorQueueStatus::Rejected | VendorQueueStatus::Timeout
                    )
                })
                || session.terminal_reason != Some(terminal_reason_for_domain(&ordered)?)
            {
                return Err(storage("exhausted routing queue is inconsistent"));
            }
        }
        RoutingSessionStatus::Cancelled | RoutingSessionStatus::Finished => {
            if !active.is_empty() {
                return Err(storage("terminal routing session has an active attempt"));
            }
        }
    }
    Ok(())
}

fn terminal_reason_for_domain(
    attempts: &[&kudicall_domain::calls::VendorQueueAttempt],
) -> Result<TerminalReason, DomainError> {
    let declined = attempts
        .iter()
        .any(|attempt| attempt.status == VendorQueueStatus::Rejected);
    let timed_out = attempts
        .iter()
        .any(|attempt| attempt.status == VendorQueueStatus::Timeout);
    terminal_reason_from_flags(declined, timed_out, attempts.is_empty())
}

fn terminal_reason_from_flags(
    declined: bool,
    timed_out: bool,
    empty: bool,
) -> Result<TerminalReason, DomainError> {
    match (declined, timed_out) {
        (true, true) => Ok(TerminalReason::Mixed),
        (true, false) => Ok(TerminalReason::AllDeclined),
        (false, true) => Ok(TerminalReason::AllTimedOut),
        (false, false) if empty => Ok(TerminalReason::NoVendorsAvailable),
        (false, false) => Err(storage("queue exhausted without a decline or timeout")),
    }
}

async fn fetch_attempts<'e, E>(
    executor: E,
    session_id: Uuid,
) -> Result<Vec<RawAttemptRow>, DomainError>
where
    E: sqlx::Executor<'e, Database = Postgres>,
{
    sqlx::query_as::<_, RawAttemptRow>(
        r#"
        SELECT id, store_id, position, status, rating_score, distance_km, response_rate,
               ring_started_at, ring_ended_at, timeout_expires_at, snapshot_name,
               snapshot_image_url, accepted_by_user_id, reason
        FROM call_vendor_queue
        WHERE routing_session_id = $1
        ORDER BY position, id
        "#,
    )
    .bind(session_id)
    .fetch_all(executor)
    .await
    .map_err(map_sqlx)
}

async fn lock_attempts(
    tx: &mut Transaction<'_, Postgres>,
    session_id: Uuid,
) -> Result<Vec<RawAttemptRow>, DomainError> {
    sqlx::query_as::<_, RawAttemptRow>(
        r#"
        SELECT id, store_id, position, status, rating_score, distance_km, response_rate,
               ring_started_at, ring_ended_at, timeout_expires_at, snapshot_name,
               snapshot_image_url, accepted_by_user_id, reason
        FROM call_vendor_queue
        WHERE routing_session_id = $1
        ORDER BY position, id
        FOR UPDATE
        "#,
    )
    .bind(session_id)
    .fetch_all(&mut **tx)
    .await
    .map_err(map_sqlx)
}

async fn lock_session_by_id(
    tx: &mut Transaction<'_, Postgres>,
    session_id: Uuid,
) -> Result<Option<RawSessionRow>, DomainError> {
    sqlx::query_as::<_, RawSessionRow>(
        r#"
        SELECT id, customer_id, channel_id, batch_id, target_kind, category_id, keyword_id,
               status, current_vendor_position, intent_type, request_description, urgency_level,
               is_one_time, location_type, frequency_type, request_images, revision,
               questionnaire_revision, accepted_attempt_id, terminal_reason, call_type,
               expires_at, created_at, updated_at, finished_at
        FROM call_routing_sessions
        WHERE id = $1
        FOR UPDATE
        "#,
    )
    .bind(session_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(map_sqlx)
}

async fn lock_aggregate_for_attempt(
    tx: &mut Transaction<'_, Postgres>,
    attempt_id: VendorQueueAttemptId,
) -> Result<Option<(RawSessionRow, Vec<RawAttemptRow>)>, DomainError> {
    // This lookup acquires no row lock. The immutable FK only tells us which
    // session must be locked first; all decisions happen after both locks.
    let session_id = sqlx::query_scalar::<_, Uuid>(
        "SELECT routing_session_id FROM call_vendor_queue WHERE id = $1",
    )
    .bind(attempt_id.as_uuid())
    .fetch_optional(&mut **tx)
    .await
    .map_err(map_sqlx)?;
    let Some(session_id) = session_id else {
        return Ok(None);
    };
    let Some(session) = lock_session_by_id(tx, session_id).await? else {
        return Ok(None);
    };
    let attempts = lock_attempts(tx, session_id).await?;
    Ok(Some((session, attempts)))
}

async fn actor_is_authorized(
    tx: &mut Transaction<'_, Postgres>,
    store_id: Uuid,
    actor_id: UserId,
) -> Result<bool, DomainError> {
    sqlx::query_scalar::<_, bool>(
        r#"
        SELECT EXISTS (
            SELECT 1 FROM stores
            WHERE id = $1 AND owner_user_id = $2
            UNION ALL
            SELECT 1 FROM store_team_members
            WHERE store_id = $1 AND user_id = $2
        ) AS "authorized!"
        "#,
    )
    .bind(store_id)
    .bind(actor_id.as_uuid())
    .fetch_one(&mut **tx)
    .await
    .map_err(map_sqlx)
}

async fn reload_locked_aggregate(
    tx: &mut Transaction<'_, Postgres>,
    session_id: Uuid,
) -> Result<RoutingSession, DomainError> {
    let session = lock_session_by_id(tx, session_id)
        .await?
        .ok_or(DomainError::RoutingSessionNotFound)?;
    let attempts = lock_attempts(tx, session_id).await?;
    hydrate(session, attempts)
}

fn attempt_by_id(
    attempts: &[RawAttemptRow],
    attempt_id: VendorQueueAttemptId,
) -> Result<&RawAttemptRow, DomainError> {
    attempts
        .iter()
        .find(|attempt| attempt.id == attempt_id.as_uuid())
        .ok_or_else(|| storage("attempt lookup disagrees with its owning session"))
}

fn terminal_reason(attempts: &[RawAttemptRow]) -> Result<TerminalReason, DomainError> {
    let declined = attempts.iter().any(|attempt| attempt.status == "REJECTED");
    let timed_out = attempts.iter().any(|attempt| attempt.status == "TIMEOUT");
    terminal_reason_from_flags(declined, timed_out, attempts.is_empty())
}

enum AdvanceKind<'a> {
    Decline {
        actor_id: UserId,
        reason: Option<&'a str>,
    },
    Timeout,
}

async fn advance(
    pool: &PgPool,
    attempt_id: VendorQueueAttemptId,
    kind: AdvanceKind<'_>,
    now: DateTime<Utc>,
    next_ring_expires_at: DateTime<Utc>,
) -> Result<AdvanceDispatchWriteOutcome, DomainError> {
    let mut tx = pool.begin().await.map_err(map_sqlx)?;
    let Some((session_row, attempts)) = lock_aggregate_for_attempt(&mut tx, attempt_id).await?
    else {
        return Ok(AdvanceDispatchWriteOutcome::NotFound);
    };
    let session_id = session_row.id;
    let session = hydrate(session_row, attempts.clone())?;
    let attempt = attempt_by_id(&attempts, attempt_id)?;

    if let AdvanceKind::Decline { actor_id, .. } = kind {
        if !actor_is_authorized(&mut tx, attempt.store_id, actor_id).await? {
            return Ok(AdvanceDispatchWriteOutcome::NotAuthorized);
        }
    }

    let attempt_status = types::decode_vendor_status(&attempt.status)?;
    if !matches!(
        attempt_status,
        VendorQueueStatus::Ringing | VendorQueueStatus::Reviewing
    ) {
        return Ok(AdvanceDispatchWriteOutcome::AttemptResolved {
            status: attempt_status,
        });
    }
    if !matches!(
        session.status,
        RoutingSessionStatus::Ringing | RoutingSessionStatus::Reviewing
    ) {
        return Ok(AdvanceDispatchWriteOutcome::SessionResolved {
            status: session.status,
        });
    }
    if matches!(kind, AdvanceKind::Timeout) {
        let expires_at = attempt
            .timeout_expires_at
            .ok_or_else(|| storage("active attempt has no timeout deadline"))?;
        if now < expires_at {
            return Ok(AdvanceDispatchWriteOutcome::NotDue { expires_at });
        }
    }

    let (settled_status, reason) = match kind {
        AdvanceKind::Decline { reason, .. } => ("REJECTED", reason),
        AdvanceKind::Timeout => ("TIMEOUT", None),
    };
    let settled = sqlx::query(
        r#"
        UPDATE call_vendor_queue
        SET status = $2, ring_ended_at = $3, timeout_expires_at = NULL, reason = $4
        WHERE id = $1 AND status IN ('RINGING', 'REVIEWING')
        "#,
    )
    .bind(attempt_id.as_uuid())
    .bind(settled_status)
    .bind(now)
    .bind(reason)
    .execute(&mut *tx)
    .await
    .map_err(map_sqlx)?;
    if settled.rows_affected() != 1 {
        return Err(storage("guarded attempt settlement lost its locked row"));
    }

    let next = attempts
        .iter()
        .find(|candidate| candidate.status == "PENDING");
    if let Some(next) = next {
        if next_ring_expires_at <= now {
            return Err(DomainError::InvalidVendorQueueAttemptTransition {
                from: VendorQueueStatus::Pending,
                to: VendorQueueStatus::Ringing,
            });
        }
        let started = sqlx::query(
            r#"
            UPDATE call_vendor_queue
            SET status = 'RINGING', ring_started_at = $2, timeout_expires_at = $3
            WHERE id = $1 AND status = 'PENDING'
            "#,
        )
        .bind(next.id)
        .bind(now)
        .bind(next_ring_expires_at)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        if started.rows_affected() != 1 {
            return Err(storage("guarded next-attempt start lost its locked row"));
        }
        let moved = sqlx::query(
            r#"
            UPDATE call_routing_sessions
            SET status = 'RINGING', current_vendor_position = $2,
                revision = revision + 1, updated_at = $3
            WHERE id = $1 AND status IN ('RINGING', 'REVIEWING')
            "#,
        )
        .bind(session_id)
        .bind(next.position)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        if moved.rows_affected() != 1 {
            return Err(storage("guarded routing advance lost its locked row"));
        }
        let aggregate = reload_locked_aggregate(&mut tx, session_id).await?;
        let next_attempt = aggregate
            .attempts
            .iter()
            .find(|candidate| candidate.id.as_uuid() == next.id)
            .cloned()
            .ok_or_else(|| storage("advanced attempt was not rehydrated"))?;
        tx.commit().await.map_err(map_sqlx)?;
        return Ok(AdvanceDispatchWriteOutcome::Advanced {
            session: Box::new(aggregate),
            next_attempt: Box::new(next_attempt),
        });
    }

    let mut settled_attempts = attempts;
    let settled_attempt = settled_attempts
        .iter_mut()
        .find(|candidate| candidate.id == attempt_id.as_uuid())
        .ok_or_else(|| storage("settled attempt disappeared from locked queue"))?;
    settled_attempt.status = settled_status.to_string();
    let terminal_reason = terminal_reason(&settled_attempts)?;
    let exhausted = sqlx::query(
        r#"
        UPDATE call_routing_sessions
        SET status = 'EXHAUSTED', revision = revision + 1, terminal_reason = $2,
            updated_at = $3, finished_at = $3
        WHERE id = $1 AND status IN ('RINGING', 'REVIEWING')
        "#,
    )
    .bind(session_id)
    .bind(types::encode_terminal_reason(terminal_reason))
    .bind(now)
    .execute(&mut *tx)
    .await
    .map_err(map_sqlx)?;
    if exhausted.rows_affected() != 1 {
        return Err(storage("guarded routing exhaustion lost its locked row"));
    }
    let aggregate = reload_locked_aggregate(&mut tx, session_id).await?;
    tx.commit().await.map_err(map_sqlx)?;
    Ok(AdvanceDispatchWriteOutcome::Exhausted {
        session: Box::new(aggregate),
    })
}

#[async_trait]
impl RoutingSessionRepository for PgRoutingSessionRepository {
    async fn create_preview(&self, session: &RoutingSession) -> Result<(), DomainError> {
        validate_aggregate(session)?;
        if session.status != RoutingSessionStatus::Previewed {
            return Err(DomainError::InvalidRoutingSessionTransition {
                from: session.status,
                to: RoutingSessionStatus::Previewed,
            });
        }
        let (target_kind, category_id, keyword_id) = match session.target {
            BulkTarget::Category(id) => ("category", Some(id), None),
            BulkTarget::Keyword(id) => ("keyword", None, Some(id.as_uuid())),
        };
        let questionnaire =
            QuestionnaireColumns::from_questionnaire(session.questionnaire.as_ref());
        let current_position =
            types::u32_to_i32(session.current_vendor_position, "current vendor position")?;
        let revision = types::u32_to_i32(session.revision, "routing revision")?;
        let questionnaire_revision =
            types::u32_to_i32(session.questionnaire_revision, "questionnaire revision")?;
        let mut attempts = session.attempts.iter().collect::<Vec<_>>();
        attempts.sort_by_key(|attempt| (attempt.position, attempt.id));

        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;
        sqlx::query(
            r#"
            INSERT INTO call_routing_sessions (
                id, customer_id, channel_id, batch_id, target_kind, category_id, keyword_id,
                status, current_vendor_position, intent_type, request_description, urgency_level,
                is_one_time, location_type, frequency_type, request_images, revision,
                questionnaire_revision, accepted_attempt_id, terminal_reason, call_type,
                expires_at, created_at, updated_at, finished_at
            ) VALUES (
                $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16,
                $17, $18, $19, $20, $21, $22, $23, $24, $25
            )
            "#,
        )
        .bind(session.id.as_uuid())
        .bind(session.customer_id.as_uuid())
        .bind(session.channel_id.as_deref())
        .bind(session.batch_id)
        .bind(target_kind)
        .bind(category_id)
        .bind(keyword_id)
        .bind(types::encode_routing_status(session.status))
        .bind(current_position)
        .bind(questionnaire.intent_type.as_deref())
        .bind(questionnaire.request_description.as_deref())
        .bind(questionnaire.urgency_level.as_deref())
        .bind(questionnaire.is_one_time)
        .bind(questionnaire.location_type.as_deref())
        .bind(questionnaire.frequency_type.as_deref())
        .bind(questionnaire.images.as_deref())
        .bind(revision)
        .bind(questionnaire_revision)
        .bind(session.accepted_attempt_id.map(|id| id.as_uuid()))
        .bind(session.terminal_reason.map(types::encode_terminal_reason))
        .bind(types::encode_call_type(session.call_type))
        .bind(session.expires_at)
        .bind(session.created_at)
        .bind(session.updated_at)
        .bind(session.finished_at)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        for attempt in attempts {
            let position = types::u32_to_i32(attempt.position, "vendor position")?;
            sqlx::query(
                r#"
                INSERT INTO call_vendor_queue (
                    id, routing_session_id, store_id, position, status, rating_score, distance_km,
                    response_rate, ring_started_at, ring_ended_at, timeout_expires_at,
                    snapshot_name, snapshot_image_url, accepted_by_user_id, reason
                ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)
                "#,
            )
            .bind(attempt.id.as_uuid())
            .bind(session.id.as_uuid())
            .bind(attempt.store_id.as_uuid())
            .bind(position)
            .bind(types::encode_vendor_status(attempt.status))
            .bind(attempt.rating_score)
            .bind(attempt.distance_km)
            .bind(attempt.response_rate)
            .bind(attempt.ring_started_at)
            .bind(attempt.ring_ended_at)
            .bind(attempt.timeout_expires_at)
            .bind(attempt.snapshot_name.as_deref())
            .bind(attempt.snapshot_image_url.as_deref())
            .bind(attempt.accepted_by_user_id.map(|id| id.as_uuid()))
            .bind(attempt.reason.as_deref())
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;
        }
        tx.commit().await.map_err(map_sqlx)?;
        Ok(())
    }

    async fn find_by_batch_for_customer(
        &self,
        batch_id: Uuid,
        customer_id: UserId,
    ) -> Result<Option<RoutingSession>, DomainError> {
        let session = sqlx::query_as::<_, RawSessionRow>(
            r#"
            SELECT id, customer_id, channel_id, batch_id, target_kind, category_id, keyword_id,
                   status, current_vendor_position, intent_type, request_description, urgency_level,
                   is_one_time, location_type, frequency_type, request_images, revision,
                   questionnaire_revision, accepted_attempt_id, terminal_reason, call_type,
                   expires_at, created_at, updated_at, finished_at
            FROM call_routing_sessions
            WHERE batch_id = $1 AND customer_id = $2
            "#,
        )
        .bind(batch_id)
        .bind(customer_id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;
        let Some(session) = session else {
            return Ok(None);
        };
        let attempts = fetch_attempts(&self.pool, session.id).await?;
        hydrate(session, attempts).map(Some)
    }

    async fn start_dispatch(
        &self,
        batch_id: Uuid,
        customer_id: UserId,
        channel_id: &str,
        questionnaire: &Questionnaire,
        now: DateTime<Utc>,
        ring_expires_at: DateTime<Utc>,
    ) -> Result<StartDispatchWriteOutcome, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;
        let session_row = sqlx::query_as::<_, RawSessionRow>(
            r#"
            SELECT id, customer_id, channel_id, batch_id, target_kind, category_id, keyword_id,
                   status, current_vendor_position, intent_type, request_description, urgency_level,
                   is_one_time, location_type, frequency_type, request_images, revision,
                   questionnaire_revision, accepted_attempt_id, terminal_reason, call_type,
                   expires_at, created_at, updated_at, finished_at
            FROM call_routing_sessions
            WHERE batch_id = $1 AND customer_id = $2
            FOR UPDATE
            "#,
        )
        .bind(batch_id)
        .bind(customer_id.as_uuid())
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        let Some(session_row) = session_row else {
            return Ok(StartDispatchWriteOutcome::NotFound);
        };
        let session_id = session_row.id;
        let attempts = lock_attempts(&mut tx, session_id).await?;
        let session = hydrate(session_row, attempts.clone())?;

        match session.status {
            RoutingSessionStatus::Ringing | RoutingSessionStatus::Reviewing => {
                return Ok(StartDispatchWriteOutcome::AlreadyActive {
                    session: Box::new(session),
                });
            }
            RoutingSessionStatus::Connected
            | RoutingSessionStatus::Cancelled
            | RoutingSessionStatus::Finished
            | RoutingSessionStatus::Exhausted => {
                return Ok(StartDispatchWriteOutcome::AlreadyTerminal {
                    status: session.status,
                });
            }
            RoutingSessionStatus::Previewed => {}
        }
        if now > session.expires_at {
            return Ok(StartDispatchWriteOutcome::Expired);
        }
        let Some(first) = attempts.first() else {
            return Ok(StartDispatchWriteOutcome::NoCandidates {
                session: Box::new(session),
            });
        };
        if ring_expires_at <= now {
            return Err(DomainError::InvalidVendorQueueAttemptTransition {
                from: VendorQueueStatus::Pending,
                to: VendorQueueStatus::Ringing,
            });
        }
        let form = QuestionnaireColumns::from_questionnaire(Some(questionnaire));
        let started_session = sqlx::query(
            r#"
            UPDATE call_routing_sessions SET
                channel_id = $2, status = 'RINGING', current_vendor_position = $3,
                intent_type = $4, request_description = $5, urgency_level = $6,
                is_one_time = $7, location_type = $8, frequency_type = $9, request_images = $10,
                revision = revision + 1, updated_at = $11
            WHERE id = $1 AND status = 'PREVIEWED' AND expires_at >= $11
            "#,
        )
        .bind(session_id)
        .bind(channel_id)
        .bind(first.position)
        .bind(form.intent_type.as_deref())
        .bind(form.request_description.as_deref())
        .bind(form.urgency_level.as_deref())
        .bind(form.is_one_time)
        .bind(form.location_type.as_deref())
        .bind(form.frequency_type.as_deref())
        .bind(form.images.as_deref())
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        if started_session.rows_affected() != 1 {
            return Err(storage("guarded dispatch start lost its locked session"));
        }
        let started_attempt = sqlx::query(
            r#"
            UPDATE call_vendor_queue
            SET status = 'RINGING', ring_started_at = $2, timeout_expires_at = $3
            WHERE id = $1 AND status = 'PENDING'
            "#,
        )
        .bind(first.id)
        .bind(now)
        .bind(ring_expires_at)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        if started_attempt.rows_affected() != 1 {
            return Err(storage("guarded first-attempt start lost its locked row"));
        }
        let aggregate = reload_locked_aggregate(&mut tx, session_id).await?;
        let attempt = aggregate
            .attempts
            .first()
            .cloned()
            .ok_or_else(|| storage("started aggregate lost its first attempt"))?;
        tx.commit().await.map_err(map_sqlx)?;
        Ok(StartDispatchWriteOutcome::Started {
            session: Box::new(aggregate),
            attempt: Box::new(attempt),
        })
    }

    async fn try_accept_attempt(
        &self,
        attempt_id: VendorQueueAttemptId,
        actor_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<AcceptAttemptWriteOutcome, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;
        let Some((session_row, attempts)) = lock_aggregate_for_attempt(&mut tx, attempt_id).await?
        else {
            return Ok(AcceptAttemptWriteOutcome::NotFound);
        };
        let session_id = session_row.id;
        let session = hydrate(session_row, attempts.clone())?;
        let attempt = attempt_by_id(&attempts, attempt_id)?;
        if !actor_is_authorized(&mut tx, attempt.store_id, actor_id).await? {
            return Ok(AcceptAttemptWriteOutcome::NotAuthorized);
        }
        let attempt_status = types::decode_vendor_status(&attempt.status)?;
        if attempt_status == VendorQueueStatus::Accepted {
            let accepted_by = attempt
                .accepted_by_user_id
                .map(UserId::from_uuid)
                .ok_or_else(|| storage("accepted attempt has no actor"))?;
            if accepted_by == actor_id {
                let domain_attempt = session
                    .attempts
                    .iter()
                    .find(|candidate| candidate.id == attempt_id)
                    .cloned()
                    .ok_or_else(|| storage("accepted attempt was not hydrated"))?;
                return Ok(AcceptAttemptWriteOutcome::AlreadyAcceptedBySelf {
                    session: Box::new(session),
                    attempt: Box::new(domain_attempt),
                });
            }
            return Ok(AcceptAttemptWriteOutcome::AcceptedByOther { accepted_by });
        }
        if !matches!(
            attempt_status,
            VendorQueueStatus::Ringing | VendorQueueStatus::Reviewing
        ) {
            return Ok(AcceptAttemptWriteOutcome::AttemptResolved {
                status: attempt_status,
            });
        }
        if !matches!(
            session.status,
            RoutingSessionStatus::Ringing | RoutingSessionStatus::Reviewing
        ) {
            return Ok(AcceptAttemptWriteOutcome::SessionResolved {
                status: session.status,
            });
        }
        let accepted = sqlx::query(
            r#"
            UPDATE call_vendor_queue SET status = 'ACCEPTED', accepted_by_user_id = $2,
                ring_ended_at = $3, timeout_expires_at = NULL
            WHERE id = $1 AND status IN ('RINGING', 'REVIEWING')
            "#,
        )
        .bind(attempt_id.as_uuid())
        .bind(actor_id.as_uuid())
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        if accepted.rows_affected() != 1 {
            return Err(storage("guarded accept lost its locked attempt"));
        }
        sqlx::query(
            r#"
            UPDATE call_vendor_queue SET status = 'SKIPPED', ring_ended_at = $2
            WHERE routing_session_id = $1 AND status = 'PENDING'
            "#,
        )
        .bind(session_id)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        let connected = sqlx::query(
            r#"
            UPDATE call_routing_sessions SET status = 'CONNECTED', accepted_attempt_id = $2,
                terminal_reason = 'accepted', revision = revision + 1,
                updated_at = $3, finished_at = $3
            WHERE id = $1 AND status IN ('RINGING', 'REVIEWING')
            "#,
        )
        .bind(session_id)
        .bind(attempt_id.as_uuid())
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        if connected.rows_affected() != 1 {
            return Err(storage("guarded connect lost its locked session"));
        }
        let aggregate = reload_locked_aggregate(&mut tx, session_id).await?;
        let domain_attempt = aggregate
            .attempts
            .iter()
            .find(|candidate| candidate.id == attempt_id)
            .cloned()
            .ok_or_else(|| storage("accepted attempt was not rehydrated"))?;
        tx.commit().await.map_err(map_sqlx)?;
        Ok(AcceptAttemptWriteOutcome::Accepted {
            session: Box::new(aggregate),
            attempt: Box::new(domain_attempt),
        })
    }

    async fn try_decline_and_advance(
        &self,
        attempt_id: VendorQueueAttemptId,
        actor_id: UserId,
        reason: Option<&str>,
        now: DateTime<Utc>,
        next_ring_expires_at: DateTime<Utc>,
    ) -> Result<AdvanceDispatchWriteOutcome, DomainError> {
        advance(
            &self.pool,
            attempt_id,
            AdvanceKind::Decline { actor_id, reason },
            now,
            next_ring_expires_at,
        )
        .await
    }

    async fn try_mark_reviewing(
        &self,
        attempt_id: VendorQueueAttemptId,
        actor_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<ReviewAttemptWriteOutcome, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;
        let Some((session_row, attempts)) = lock_aggregate_for_attempt(&mut tx, attempt_id).await?
        else {
            return Ok(ReviewAttemptWriteOutcome::NotFound);
        };
        let session_id = session_row.id;
        let session = hydrate(session_row, attempts.clone())?;
        let attempt = attempt_by_id(&attempts, attempt_id)?;
        if !actor_is_authorized(&mut tx, attempt.store_id, actor_id).await? {
            return Ok(ReviewAttemptWriteOutcome::NotAuthorized);
        }
        let attempt_status = types::decode_vendor_status(&attempt.status)?;
        if attempt_status == VendorQueueStatus::Reviewing {
            let domain_attempt = session
                .attempts
                .iter()
                .find(|candidate| candidate.id == attempt_id)
                .cloned()
                .ok_or_else(|| storage("reviewing attempt was not hydrated"))?;
            return Ok(ReviewAttemptWriteOutcome::AlreadyReviewing {
                session: Box::new(session),
                attempt: Box::new(domain_attempt),
            });
        }
        if attempt_status != VendorQueueStatus::Ringing {
            return Ok(ReviewAttemptWriteOutcome::AttemptResolved {
                status: attempt_status,
            });
        }
        if session.status != RoutingSessionStatus::Ringing {
            return Ok(ReviewAttemptWriteOutcome::SessionResolved {
                status: session.status,
            });
        }
        let reviewed = sqlx::query(
            "UPDATE call_vendor_queue SET status = 'REVIEWING' WHERE id = $1 AND status = 'RINGING'",
        )
        .bind(attempt_id.as_uuid())
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        if reviewed.rows_affected() != 1 {
            return Err(storage("guarded review lost its locked attempt"));
        }
        let marked = sqlx::query(
            r#"
            UPDATE call_routing_sessions
            SET status = 'REVIEWING', revision = revision + 1, updated_at = $2
            WHERE id = $1 AND status = 'RINGING'
            "#,
        )
        .bind(session_id)
        .bind(now)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        if marked.rows_affected() != 1 {
            return Err(storage("guarded review lost its locked session"));
        }
        let aggregate = reload_locked_aggregate(&mut tx, session_id).await?;
        let domain_attempt = aggregate
            .attempts
            .iter()
            .find(|candidate| candidate.id == attempt_id)
            .cloned()
            .ok_or_else(|| storage("reviewed attempt was not rehydrated"))?;
        tx.commit().await.map_err(map_sqlx)?;
        Ok(ReviewAttemptWriteOutcome::Marked {
            session: Box::new(aggregate),
            attempt: Box::new(domain_attempt),
        })
    }

    async fn try_timeout_and_advance(
        &self,
        attempt_id: VendorQueueAttemptId,
        now: DateTime<Utc>,
        next_ring_expires_at: DateTime<Utc>,
    ) -> Result<AdvanceDispatchWriteOutcome, DomainError> {
        advance(
            &self.pool,
            attempt_id,
            AdvanceKind::Timeout,
            now,
            next_ring_expires_at,
        )
        .await
    }

    async fn list_due_attempt_ids(
        &self,
        now: DateTime<Utc>,
        limit: u32,
    ) -> Result<Vec<VendorQueueAttemptId>, DomainError> {
        let rows = sqlx::query_scalar::<_, Uuid>(
            r#"
            SELECT id FROM call_vendor_queue
            WHERE status IN ('RINGING', 'REVIEWING') AND timeout_expires_at <= $1
            ORDER BY timeout_expires_at, id
            LIMIT $2
            "#,
        )
        .bind(now)
        .bind(i64::from(limit))
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(rows
            .into_iter()
            .map(VendorQueueAttemptId::from_uuid)
            .collect())
    }
}

#[cfg(test)]
#[path = "tests/routing_session_repository.rs"]
mod tests;

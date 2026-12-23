use crate::db::DbPool;
use crate::errors::AppError;
use crate::models::call::call::Call;
use chrono::{DateTime, Utc};
use sqlx::FromRow;
use uuid::Uuid;

/// Which side of a call the authenticated user is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParticipantRole {
    Caller,
    Callee,
}

/// Per-channel timing/outcome fields added for the call-control API.
/// Kept separate from `Call` so the existing `query_as!` macros elsewhere
/// (which list columns explicitly) don't need to change.
#[derive(Debug, Clone, FromRow)]
pub struct CallControlMeta {
    pub accepted_at: Option<DateTime<Utc>>,
    pub declined_at: Option<DateTime<Utc>>,
    pub decline_reason: Option<String>,
    pub other_reason: Option<String>,
    pub ended_at: Option<DateTime<Utc>>,
    pub ended_by: Option<Uuid>,
    pub duration_seconds: Option<i32>,
}

/// Resolve the `{id}` path param to a canonical channel_id. Accepts either
/// a `channel_id` or the `calls.id` UUID (what the spec calls `call_uuid`).
///
/// A sequential-routing (keyword/category batch dispatch) call never gets a
/// `calls` row — `SequentialRoutingService` only ever writes `routing_sessions`
/// and `vendor_queue`. Without the `routing_sessions` fallback below, every
/// `/v1/calls/{id}/{accept,decline,end,status}` call for that call type
/// 404s here before `accept_call`'s sequential-routing branch is ever
/// reached, even though that branch is fully implemented. Confirmed live
/// 2026-08-24: vendor taps accept, nothing happens server-side, the ring
/// times out and the caller sees "no vendor responded".
pub async fn resolve_channel_id(pool: &DbPool, id: &str) -> Result<String, AppError> {
    if let Ok(uuid) = Uuid::parse_str(id) {
        if let Some(channel_id) =
            sqlx::query_scalar::<_, String>("SELECT channel_id FROM calls WHERE id = $1")
                .bind(uuid)
                .fetch_optional(pool)
                .await?
        {
            return Ok(channel_id);
        }
    }

    let exists: bool =
        sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM calls WHERE channel_id = $1)")
            .bind(id)
            .fetch_one(pool)
            .await?;

    if exists {
        return Ok(id.to_string());
    }

    let routing_session_exists: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM routing_sessions WHERE channel_id = $1)",
    )
    .bind(id)
    .fetch_one(pool)
    .await?;

    if routing_session_exists {
        Ok(id.to_string())
    } else {
        Err(AppError::NotFoundError("call not found".to_string()))
    }
}

/// Fetch every row sharing a channel_id (one row per resolved callee in a
/// fan-out store call; exactly one row for a direct 1:1 call).
pub async fn fetch_channel_calls(pool: &DbPool, channel_id: &str) -> Result<Vec<Call>, AppError> {
    let calls = sqlx::query_as::<_, Call>(
        r#"
        SELECT id, caller_id, callee_id, call_type, channel_id, token, status, store_id,
               intent_type, request_description, urgency_level,
               is_one_time, location_type, frequency_type,
               questionnaire_confirmed, created_at
        FROM calls
        WHERE channel_id = $1
        "#,
    )
    .bind(channel_id)
    .fetch_all(pool)
    .await?;

    if calls.is_empty() {
        return Err(AppError::NotFoundError("call not found".to_string()));
    }

    Ok(calls)
}

/// Determine the authenticated user's role on this call, if any.
pub fn participant_role(calls: &[Call], user_id: &str) -> Option<ParticipantRole> {
    if calls.iter().any(|c| c.caller_id == user_id) {
        return Some(ParticipantRole::Caller);
    }
    if calls.iter().any(|c| c.callee_id == user_id) {
        return Some(ParticipantRole::Callee);
    }
    None
}

/// Require that `user_id` holds one of `allowed` roles on this call.
pub fn require_participant(
    calls: &[Call],
    user_id: &str,
    allowed: &[ParticipantRole],
) -> Result<ParticipantRole, AppError> {
    match participant_role(calls, user_id) {
        Some(role) if allowed.contains(&role) => Ok(role),
        Some(_) => Err(AppError::ForbiddenError("not a participant".to_string())),
        None => Err(AppError::ForbiddenError("not a participant".to_string())),
    }
}

/// Fetch the shared timing/outcome metadata for a channel. Scoped to a
/// specific callee_id when present (decline_reason/declined_at are per
/// recipient in a fan-out call); otherwise returns the first row's data.
pub async fn fetch_control_meta(
    pool: &DbPool,
    channel_id: &str,
    callee_id: Option<&str>,
) -> Result<CallControlMeta, AppError> {
    let meta = if let Some(callee_id) = callee_id {
        sqlx::query_as::<_, CallControlMeta>(
            r#"
            SELECT accepted_at, declined_at, decline_reason, other_reason,
                   ended_at, ended_by, duration_seconds
            FROM calls
            WHERE channel_id = $1 AND callee_id = $2
            LIMIT 1
            "#,
        )
        .bind(channel_id)
        .bind(callee_id)
        .fetch_optional(pool)
        .await?
    } else {
        sqlx::query_as::<_, CallControlMeta>(
            r#"
            SELECT accepted_at, declined_at, decline_reason, other_reason,
                   ended_at, ended_by, duration_seconds
            FROM calls
            WHERE channel_id = $1
            LIMIT 1
            "#,
        )
        .bind(channel_id)
        .fetch_optional(pool)
        .await?
    };

    meta.ok_or_else(|| AppError::NotFoundError("call not found".to_string()))
}

/// Sanitize a free-text decline reason: strip control chars, cap at 100 chars.
pub fn sanitize_other_reason(input: &str) -> String {
    let cleaned: String = input.chars().filter(|c| !c.is_control()).collect();
    cleaned.chars().take(100).collect()
}

/// Result of an accept attempt.
pub enum AcceptOutcome {
    /// This call won the accept race; `accepted_at` for the new state.
    Won { accepted_at: DateTime<Utc> },
    /// This callee already accepted earlier (idempotency safety net).
    AlreadyAcceptedBySelf { accepted_at: Option<DateTime<Utc>> },
    /// Someone else (in a fan-out group) already accepted.
    LostRace { accepted_by: String },
    /// The call is terminal for a different reason (declined/ended/missed).
    Terminal { status: String, ended_at: Option<DateTime<Utc>> },
}

/// Accept a call on behalf of one callee. Scoped to that callee's own row so
/// that, for fan-out store calls, exactly one callee can win — the DB's
/// `WHERE ... AND status = 'ringing'` guard makes only one concurrent
/// UPDATE affect a row. On a win, every other still-ringing row on the
/// channel is dismissed to `missed` (lost the race).
pub async fn mark_accepted(
    pool: &DbPool,
    channel_id: &str,
    callee_id: &str,
) -> Result<AcceptOutcome, AppError> {
    let now = Utc::now();

    let claimed = sqlx::query(
        r#"
        UPDATE calls
        SET status = 'accepted', accepted_at = $1
        WHERE channel_id = $2 AND callee_id = $3 AND status = 'ringing'
        "#,
    )
    .bind(now)
    .bind(channel_id)
    .bind(callee_id)
    .execute(pool)
    .await?
    .rows_affected()
        > 0;

    if claimed {
        sqlx::query(
            r#"
            UPDATE calls
            SET status = 'missed', ended_at = $1
            WHERE channel_id = $2 AND callee_id != $3 AND status = 'ringing'
            "#,
        )
        .bind(now)
        .bind(channel_id)
        .bind(callee_id)
        .execute(pool)
        .await?;

        return Ok(AcceptOutcome::Won { accepted_at: now });
    }

    // Didn't win the scoped update — figure out why.
    let row: Option<(String, Option<DateTime<Utc>>)> = sqlx::query_as(
        "SELECT status, accepted_at FROM calls WHERE channel_id = $1 AND callee_id = $2",
    )
    .bind(channel_id)
    .bind(callee_id)
    .fetch_optional(pool)
    .await?;

    let (my_status, my_accepted_at) = match row {
        Some(r) => r,
        None => return Err(AppError::NotFoundError("call not found".to_string())),
    };

    if my_status == "accepted" {
        return Ok(AcceptOutcome::AlreadyAcceptedBySelf {
            accepted_at: my_accepted_at,
        });
    }

    let winner: Option<String> = sqlx::query_scalar(
        "SELECT callee_id FROM calls WHERE channel_id = $1 AND status = 'accepted' LIMIT 1",
    )
    .bind(channel_id)
    .fetch_optional(pool)
    .await?;

    if let Some(accepted_by) = winner {
        return Ok(AcceptOutcome::LostRace { accepted_by });
    }

    let ended_at: Option<DateTime<Utc>> = sqlx::query_scalar(
        "SELECT ended_at FROM calls WHERE channel_id = $1 AND callee_id = $2",
    )
    .bind(channel_id)
    .bind(callee_id)
    .fetch_optional(pool)
    .await?
    .flatten();

    Ok(AcceptOutcome::Terminal {
        status: my_status,
        ended_at,
    })
}

/// LiveKit server URL for clients to connect to, preserving the ws(s)://
/// scheme (unlike `DirectCallConfig.livekit_url`, which is normalized to
/// http(s):// for the PSTN/SIP trunk). Mirrors the lookup order the legacy
/// WS CallAccepted broadcast used.
pub fn livekit_server_url() -> String {
    std::env::var("LIVEKIT_SERVER_URL")
        .or_else(|_| std::env::var("LIVEKIT_URL"))
        .or_else(|_| std::env::var("LIVEKIT_API_URL"))
        .unwrap_or_else(|_| {
            log::warn!(
                "LIVEKIT_SERVER_URL / LIVEKIT_URL / LIVEKIT_API_URL not set — \
                 clients will receive ws://localhost:7880 and cannot connect to LiveKit"
            );
            "ws://localhost:7880".to_string()
        })
}

/// Decline a call on behalf of a single callee's row only. Returns `true` if
/// every recipient on this channel has now declined (caller should be told
/// the call is over), `false` if other recipients are still ringing or the
/// call was already accepted elsewhere.
pub async fn mark_declined(
    pool: &DbPool,
    channel_id: &str,
    callee_id: &str,
    decline_reason: Option<&str>,
    other_reason: Option<&str>,
) -> Result<bool, AppError> {
    let now = Utc::now();
    sqlx::query(
        r#"
        UPDATE calls
        SET status = 'declined', declined_at = $1, decline_reason = $2, other_reason = $3
        WHERE channel_id = $4 AND callee_id = $5 AND status = 'ringing'
        "#,
    )
    .bind(now)
    .bind(decline_reason)
    .bind(other_reason)
    .bind(channel_id)
    .bind(callee_id)
    .execute(pool)
    .await?;

    let still_ringing: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM calls WHERE channel_id = $1 AND status = 'ringing')",
    )
    .bind(channel_id)
    .fetch_one(pool)
    .await?;

    let any_accepted: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM calls WHERE channel_id = $1 AND status = 'accepted')",
    )
    .bind(channel_id)
    .fetch_one(pool)
    .await?;

    Ok(!still_ringing && !any_accepted)
}

/// `accepted_at` for whichever row on this channel actually won the accept
/// race (loser rows never get `accepted_at` set).
pub async fn accepted_at_for_channel(
    pool: &DbPool,
    channel_id: &str,
) -> Result<Option<DateTime<Utc>>, AppError> {
    let accepted_at: Option<DateTime<Utc>> = sqlx::query_scalar(
        "SELECT accepted_at FROM calls WHERE channel_id = $1 AND status = 'accepted' LIMIT 1",
    )
    .bind(channel_id)
    .fetch_optional(pool)
    .await?
    .flatten();

    Ok(accepted_at)
}

/// Outcome of a terminate-call-state-machine transition.
pub struct TerminationOutcome {
    pub status: &'static str, // "ended" | "missed"
    pub ended_at: DateTime<Utc>,
    pub duration_seconds: Option<i32>,
}

/// Terminate a call's state machine (distinct from `CallService::leave_call`,
/// which only manages the separate `call_participants` room-bookkeeping
/// table). Transitions every row on the channel together:
///   - ringing -> missed (caller cancelled before anyone answered)
///   - accepted -> ended (duration computed from accepted_at)
pub async fn mark_terminated(
    pool: &DbPool,
    channel_id: &str,
    ended_by: Uuid,
    was_accepted: bool,
    accepted_at: Option<DateTime<Utc>>,
) -> Result<TerminationOutcome, AppError> {
    let now = Utc::now();
    let status = if was_accepted { "ended" } else { "missed" };
    let duration_seconds = if was_accepted {
        accepted_at.map(|a| (now - a).num_seconds().max(0) as i32)
    } else {
        None
    };

    sqlx::query(
        r#"
        UPDATE calls
        SET status = $1, ended_at = $2, ended_by = $3, duration_seconds = $4
        WHERE channel_id = $5
        "#,
    )
    .bind(status)
    .bind(now)
    .bind(ended_by)
    .bind(duration_seconds)
    .bind(channel_id)
    .execute(pool)
    .await?;

    Ok(TerminationOutcome {
        status,
        ended_at: now,
        duration_seconds,
    })
}

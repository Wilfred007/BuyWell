//! `PgIdempotencyStore`: the Postgres adapter that makes a retried money
//! request harmless (P7-04).

use async_trait::async_trait;
use kudicall_common::{IdempotencyKey, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::port::{
    CachedResponse, IdempotencyOutcome, IdempotencyStore, RequestFingerprint,
};
use sqlx::PgPool;

use crate::postgres::map_sqlx;
use crate::postgres::wallet::types::DbIdempotencyStatus;

/// How long a claim is kept before a sweeper may remove it, in hours.
///
/// Twenty-four hours is the window a client may retry within (the
/// `idempotency_keys` design). It is applied with the database's clock
/// rather than an injected one: this is an adapter, and the row's expiry is
/// storage housekeeping rather than a domain decision.
const CLAIM_TTL_HOURS: i32 = 24;

/// Try to win the claim. `true` means this caller now holds it.
///
/// One statement decides the race: the insert either wins or returns nothing,
/// so there is no read-then-write gap for a concurrent retry to slip through.
/// Shared by the standalone store and by the unit of work, which runs the very
/// same claim inside the movement's transaction.
pub(crate) async fn try_claim<'e, E>(
    executor: E,
    user_id: UserId,
    key: IdempotencyKey,
    endpoint: &str,
    fingerprint: &RequestFingerprint,
) -> Result<bool, DomainError>
where
    E: sqlx::PgExecutor<'e>,
{
    let claimed = sqlx::query_scalar!(
        r#"
        INSERT INTO idempotency_keys
            (id, user_id, idempotency_key, endpoint, request_fingerprint, status, expires_at)
        VALUES ($1, $2, $3, $4, $5, 'in_progress'::idempotency_status,
                now() + make_interval(hours => $6::int))
        ON CONFLICT (user_id, idempotency_key) DO NOTHING
        RETURNING id
        "#,
        uuid::Uuid::new_v4(),
        user_id.as_uuid(),
        key.as_uuid(),
        endpoint,
        fingerprint.as_str(),
        CLAIM_TTL_HOURS,
    )
    .fetch_optional(executor)
    .await
    .map_err(map_sqlx)?;

    Ok(claimed.is_some())
}

/// Classify the row that beat us to the claim.
pub(crate) async fn classify_existing<'e, E>(
    executor: E,
    user_id: UserId,
    key: IdempotencyKey,
    endpoint: &str,
    fingerprint: &RequestFingerprint,
) -> Result<IdempotencyOutcome, DomainError>
where
    E: sqlx::PgExecutor<'e>,
{
    let existing = sqlx::query!(
        r#"
        SELECT endpoint, request_fingerprint,
               status AS "status: DbIdempotencyStatus",
               response_body::text AS response_body
        FROM idempotency_keys
        WHERE user_id = $1 AND idempotency_key = $2
        "#,
        user_id.as_uuid(),
        key.as_uuid()
    )
    .fetch_optional(executor)
    .await
    .map_err(map_sqlx)?
    .ok_or_else(|| {
        // The insert lost the conflict, so the row exists. If it does not,
        // something deleted it underneath us and no answer here is safe.
        DomainError::Storage("idempotency row vanished between insert and read".to_string())
    })?;

    // Fingerprint before status, deliberately: a mismatched fingerprint on a
    // *succeeded* row is still a conflict, not a replay. Returning the first
    // request's response to a different second request is the failure this
    // whole mechanism exists to prevent.
    if existing.request_fingerprint != fingerprint.as_str() || existing.endpoint != endpoint {
        return Ok(IdempotencyOutcome::Conflict);
    }

    Ok(match existing.status {
        DbIdempotencyStatus::InProgress => IdempotencyOutcome::InProgress,
        DbIdempotencyStatus::Failed => IdempotencyOutcome::Failed,
        DbIdempotencyStatus::Succeeded => {
            let body = existing.response_body.ok_or_else(|| {
                // The CHECK constraint makes this unreachable; if it is
                // reached, replaying an empty response is worse than failing.
                DomainError::Storage("succeeded idempotency row has no response".to_string())
            })?;
            IdempotencyOutcome::Succeeded(CachedResponse::new(body))
        }
    })
}

/// Record the response a later retry replays. Only an in-progress claim may
/// complete: a `succeed` against any other state means the caller has lost track
/// of its own claim, and silently overwriting a terminal row would hide that.
pub(crate) async fn complete_claim<'e, E>(
    executor: E,
    user_id: UserId,
    key: IdempotencyKey,
    response: CachedResponse,
) -> Result<(), DomainError>
where
    E: sqlx::PgExecutor<'e>,
{
    let updated = sqlx::query!(
        r#"
        UPDATE idempotency_keys
        SET status = 'succeeded'::idempotency_status,
            response_body = $3::text::jsonb,
            updated_at = now()
        WHERE user_id = $1
          AND idempotency_key = $2
          AND status = 'in_progress'::idempotency_status
        "#,
        user_id.as_uuid(),
        key.as_uuid(),
        response.as_str(),
    )
    .execute(executor)
    .await
    .map_err(map_sqlx)?
    .rows_affected();

    if updated == 0 {
        return Err(DomainError::Storage(
            "no in-progress idempotency claim to complete".to_string(),
        ));
    }
    Ok(())
}

/// Postgres-backed [`IdempotencyStore`].
///
/// **Postgres, not Redis**, and the reason is the `UNIQUE (user_id,
/// idempotency_key)` constraint: it is what decides the race between two
/// concurrent retries, so exactly one caller is told
/// [`Started`](IdempotencyOutcome::Started). A cache without that guarantee
/// cannot make the promise, and the promise is what stops a double payout.
pub struct PgIdempotencyStore {
    pool: PgPool,
}

impl PgIdempotencyStore {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl IdempotencyStore for PgIdempotencyStore {
    async fn begin(
        &self,
        user_id: UserId,
        key: IdempotencyKey,
        endpoint: &str,
        fingerprint: &RequestFingerprint,
    ) -> Result<IdempotencyOutcome, DomainError> {
        if try_claim(&self.pool, user_id, key, endpoint, fingerprint).await? {
            return Ok(IdempotencyOutcome::Started);
        }
        classify_existing(&self.pool, user_id, key, endpoint, fingerprint).await
    }

    async fn succeed(
        &self,
        user_id: UserId,
        key: IdempotencyKey,
        response: CachedResponse,
    ) -> Result<(), DomainError> {
        complete_claim(&self.pool, user_id, key, response).await
    }

    async fn fail(&self, user_id: UserId, key: IdempotencyKey) -> Result<(), DomainError> {
        let updated = sqlx::query!(
            r#"
            UPDATE idempotency_keys
            SET status = 'failed'::idempotency_status,
                updated_at = now()
            WHERE user_id = $1
              AND idempotency_key = $2
              AND status = 'in_progress'::idempotency_status
            "#,
            user_id.as_uuid(),
            key.as_uuid()
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?
        .rows_affected();

        if updated == 0 {
            return Err(DomainError::Storage(
                "no in-progress idempotency claim to release".to_string(),
            ));
        }
        Ok(())
    }
}

//! PostgreSQL adapter for channel-scoped call-participant presence.

use chrono::{DateTime, Utc};
use kudicall_common::{CallParticipantId, UserId};
use kudicall_domain::calls::port::{CallParticipantRepository, LeaveParticipantOutcome};
use kudicall_domain::calls::{CallParticipant, CallParticipantStatus};
use kudicall_domain::error::DomainError;
use sqlx::PgPool;

/// PostgreSQL-backed call-participant presence repository.
pub struct PgCallParticipantRepository {
    pool: PgPool,
}

impl PgCallParticipantRepository {
    /// Build the adapter from the shared pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn status_from_db(value: &str) -> Result<CallParticipantStatus, DomainError> {
    match value {
        "connected" => Ok(CallParticipantStatus::Connected),
        "disconnected" => Ok(CallParticipantStatus::Disconnected),
        other => Err(DomainError::Storage(format!(
            "unknown call participant status {other:?}"
        ))),
    }
}

fn participant(
    id: uuid::Uuid,
    channel_id: String,
    user_id: uuid::Uuid,
    joined_at: DateTime<Utc>,
    left_at: Option<DateTime<Utc>>,
    status: String,
) -> Result<CallParticipant, DomainError> {
    Ok(CallParticipant {
        id: CallParticipantId::from_uuid(id),
        channel_id,
        user_id: UserId::from_uuid(user_id),
        joined_at,
        left_at,
        status: status_from_db(&status)?,
    })
}

#[async_trait::async_trait]
impl CallParticipantRepository for PgCallParticipantRepository {
    async fn connect(
        &self,
        id: CallParticipantId,
        channel_id: &str,
        user_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<CallParticipant, DomainError> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|error| DomainError::Storage(error.to_string()))?;
        lock_channel(&mut transaction, channel_id).await?;
        let row = sqlx::query_as::<
            _,
            (
                uuid::Uuid,
                String,
                uuid::Uuid,
                DateTime<Utc>,
                Option<DateTime<Utc>>,
                String,
            ),
        >(
            r#"
            INSERT INTO call_session_participants
                (id, channel_id, user_id, joined_at, left_at, status, updated_at)
            VALUES ($1, $2, $3, $4, NULL, 'connected', $4)
            ON CONFLICT (channel_id, user_id) DO UPDATE SET
                joined_at = EXCLUDED.joined_at,
                left_at = NULL,
                status = 'connected',
                updated_at = EXCLUDED.updated_at
            RETURNING id, channel_id, user_id, joined_at, left_at, status
            "#,
        )
        .bind(id.as_uuid())
        .bind(channel_id)
        .bind(user_id.as_uuid())
        .bind(now)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|error| DomainError::Storage(error.to_string()))?;
        transaction
            .commit()
            .await
            .map_err(|error| DomainError::Storage(error.to_string()))?;
        participant(row.0, row.1, row.2, row.3, row.4, row.5)
    }

    async fn disconnect(
        &self,
        channel_id: &str,
        user_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<LeaveParticipantOutcome, DomainError> {
        let mut transaction = self
            .pool
            .begin()
            .await
            .map_err(|error| DomainError::Storage(error.to_string()))?;
        lock_channel(&mut transaction, channel_id).await?;
        let row = sqlx::query_as::<
            _,
            (
                uuid::Uuid,
                String,
                uuid::Uuid,
                DateTime<Utc>,
                Option<DateTime<Utc>>,
                String,
            ),
        >(
            r#"
            UPDATE call_session_participants
            SET status = 'disconnected', left_at = $3, updated_at = $3
            WHERE channel_id = $1 AND user_id = $2 AND status = 'connected'
            RETURNING id, channel_id, user_id, joined_at, left_at, status
            "#,
        )
        .bind(channel_id)
        .bind(user_id.as_uuid())
        .bind(now)
        .fetch_optional(&mut *transaction)
        .await
        .map_err(|error| DomainError::Storage(error.to_string()))?;
        let connected_remaining = sqlx::query_scalar::<_, i64>(
            r#"
            SELECT COUNT(*) AS "count!"
            FROM call_session_participants
            WHERE channel_id = $1 AND status = 'connected'
            "#,
        )
        .bind(channel_id)
        .fetch_one(&mut *transaction)
        .await
        .map_err(|error| DomainError::Storage(error.to_string()))?;
        transaction
            .commit()
            .await
            .map_err(|error| DomainError::Storage(error.to_string()))?;
        let participant = row
            .map(|row| participant(row.0, row.1, row.2, row.3, row.4, row.5))
            .transpose()?;
        Ok(LeaveParticipantOutcome {
            participant,
            connected_remaining: u64::try_from(connected_remaining).map_err(|_| {
                DomainError::Storage("connected participant count was negative".to_string())
            })?,
        })
    }

    async fn list_connected(&self, channel_id: &str) -> Result<Vec<CallParticipant>, DomainError> {
        let rows = sqlx::query_as::<
            _,
            (
                uuid::Uuid,
                String,
                uuid::Uuid,
                DateTime<Utc>,
                Option<DateTime<Utc>>,
                String,
            ),
        >(
            r#"
            SELECT id, channel_id, user_id, joined_at, left_at, status
            FROM call_session_participants
            WHERE channel_id = $1 AND status = 'connected'
            ORDER BY joined_at, id
            "#,
        )
        .bind(channel_id)
        .fetch_all(&self.pool)
        .await
        .map_err(|error| DomainError::Storage(error.to_string()))?;
        rows.into_iter()
            .map(|row| participant(row.0, row.1, row.2, row.3, row.4, row.5))
            .collect()
    }
}

async fn lock_channel(
    transaction: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    channel_id: &str,
) -> Result<(), DomainError> {
    sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
        .bind(channel_id)
        .execute(&mut **transaction)
        .await
        .map_err(|error| DomainError::Storage(error.to_string()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn seed_user(pool: &PgPool, id: UserId) {
        sqlx::query!(
            "INSERT INTO users (id, phone_number) VALUES ($1, $2)",
            id.as_uuid(),
            format!("+234{}", &id.to_string()[..10]),
        )
        .execute(pool)
        .await
        .unwrap();
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn connect_then_list_connected_round_trips(pool: PgPool) {
        let user = UserId::generate();
        seed_user(&pool, user).await;
        let repo = PgCallParticipantRepository::new(pool);
        let now = Utc::now();

        let connected = repo
            .connect(CallParticipantId::generate(), "channel-1", user, now)
            .await
            .unwrap();
        assert_eq!(connected.status, CallParticipantStatus::Connected);
        assert!(connected.left_at.is_none());

        let listed = repo.list_connected("channel-1").await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].user_id, user);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn reconnecting_keeps_a_single_row_and_clears_left_at(pool: PgPool) {
        let user = UserId::generate();
        seed_user(&pool, user).await;
        let repo = PgCallParticipantRepository::new(pool);
        let t0 = Utc::now();

        repo.connect(CallParticipantId::generate(), "channel-1", user, t0)
            .await
            .unwrap();
        let t1 = t0 + chrono::Duration::seconds(5);
        repo.disconnect("channel-1", user, t1).await.unwrap();
        let t2 = t1 + chrono::Duration::seconds(5);
        let reconnected = repo
            .connect(CallParticipantId::generate(), "channel-1", user, t2)
            .await
            .unwrap();

        assert_eq!(reconnected.status, CallParticipantStatus::Connected);
        assert!(reconnected.left_at.is_none());
        // Postgres `TIMESTAMPTZ` is microsecond-precision; `Utc::now()`-derived
        // values carry nanoseconds, so compare truncated to what the column
        // actually stores rather than the in-memory value bit-for-bit.
        assert_eq!(
            reconnected.joined_at.timestamp_micros(),
            t2.timestamp_micros()
        );

        let listed = repo.list_connected("channel-1").await.unwrap();
        assert_eq!(
            listed.len(),
            1,
            "reconnect must not accumulate a second row"
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn disconnect_reports_remaining_connected_count(pool: PgPool) {
        let a = UserId::generate();
        let b = UserId::generate();
        seed_user(&pool, a).await;
        seed_user(&pool, b).await;
        let repo = PgCallParticipantRepository::new(pool);
        let now = Utc::now();

        repo.connect(CallParticipantId::generate(), "channel-1", a, now)
            .await
            .unwrap();
        repo.connect(CallParticipantId::generate(), "channel-1", b, now)
            .await
            .unwrap();

        let outcome = repo.disconnect("channel-1", a, now).await.unwrap();
        assert_eq!(outcome.connected_remaining, 1);
        assert_eq!(
            outcome.participant.unwrap().status,
            CallParticipantStatus::Disconnected
        );

        let outcome = repo.disconnect("channel-1", b, now).await.unwrap();
        assert_eq!(outcome.connected_remaining, 0);

        assert!(repo.list_connected("channel-1").await.unwrap().is_empty());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn disconnecting_an_already_disconnected_user_returns_no_participant(pool: PgPool) {
        let user = UserId::generate();
        seed_user(&pool, user).await;
        let repo = PgCallParticipantRepository::new(pool);
        let now = Utc::now();

        repo.connect(CallParticipantId::generate(), "channel-1", user, now)
            .await
            .unwrap();
        repo.disconnect("channel-1", user, now).await.unwrap();

        let outcome = repo.disconnect("channel-1", user, now).await.unwrap();
        assert!(outcome.participant.is_none());
        assert_eq!(outcome.connected_remaining, 0);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn list_connected_is_scoped_to_its_channel(pool: PgPool) {
        let a = UserId::generate();
        let b = UserId::generate();
        seed_user(&pool, a).await;
        seed_user(&pool, b).await;
        let repo = PgCallParticipantRepository::new(pool);
        let now = Utc::now();

        repo.connect(CallParticipantId::generate(), "channel-1", a, now)
            .await
            .unwrap();
        repo.connect(CallParticipantId::generate(), "channel-2", b, now)
            .await
            .unwrap();

        let listed = repo.list_connected("channel-1").await.unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].user_id, a);
    }
}

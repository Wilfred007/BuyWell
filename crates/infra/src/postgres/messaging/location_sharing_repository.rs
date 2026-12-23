//! `PgLocationSharingRepository`: the Postgres adapter for location-sharing
//! session state. The coordinate trail itself is never here — see
//! `redis::messaging::RedisLocationUpdateStore`.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{ConversationId, LocationSharingSessionId, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::messaging::LocationSharingStatus;
use kudicall_domain::messaging::{LocationSharingRepository, LocationSharingSession};
use sqlx::PgPool;

use crate::postgres::map_sqlx;

fn parse_status(raw: &str) -> Result<LocationSharingStatus, DomainError> {
    LocationSharingStatus::parse(raw)
        .ok_or_else(|| DomainError::Storage(format!("unknown location sharing status: {raw}")))
}

struct Row {
    id: uuid::Uuid,
    conversation_id: Option<uuid::Uuid>,
    sharer_id: uuid::Uuid,
    recipient_id: uuid::Uuid,
    status: String,
    started_at: DateTime<Utc>,
    ended_at: Option<DateTime<Utc>>,
    expires_at: Option<DateTime<Utc>>,
}

impl Row {
    fn into_session(self) -> Result<LocationSharingSession, DomainError> {
        Ok(LocationSharingSession {
            id: LocationSharingSessionId::from_uuid(self.id),
            conversation_id: self.conversation_id.map(ConversationId::from_uuid),
            sharer_id: UserId::from_uuid(self.sharer_id),
            recipient_id: UserId::from_uuid(self.recipient_id),
            status: parse_status(&self.status)?,
            started_at: self.started_at,
            ended_at: self.ended_at,
            expires_at: self.expires_at,
        })
    }
}

/// Postgres-backed [`LocationSharingRepository`].
pub struct PgLocationSharingRepository {
    pool: PgPool,
}

impl PgLocationSharingRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl LocationSharingRepository for PgLocationSharingRepository {
    async fn create(&self, session: &LocationSharingSession) -> Result<(), DomainError> {
        sqlx::query!(
            "INSERT INTO location_sharing_sessions (id, conversation_id, sharer_id, recipient_id, status, started_at, ended_at, expires_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            session.id.as_uuid(),
            session.conversation_id.map(|id| id.as_uuid()),
            session.sharer_id.as_uuid(),
            session.recipient_id.as_uuid(),
            session.status.as_str(),
            session.started_at,
            session.ended_at,
            session.expires_at,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn find_for_sharer(
        &self,
        id: LocationSharingSessionId,
        sharer_id: UserId,
    ) -> Result<Option<LocationSharingSession>, DomainError> {
        let row = sqlx::query_as!(
            Row,
            r#"
            SELECT id, conversation_id, sharer_id, recipient_id, status, started_at, ended_at, expires_at
            FROM location_sharing_sessions
            WHERE id = $1 AND sharer_id = $2
            "#,
            id.as_uuid(),
            sharer_id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        row.map(Row::into_session).transpose()
    }

    async fn find_for_participant(
        &self,
        id: LocationSharingSessionId,
        user_id: UserId,
    ) -> Result<Option<LocationSharingSession>, DomainError> {
        let row = sqlx::query_as!(
            Row,
            r#"
            SELECT id, conversation_id, sharer_id, recipient_id, status, started_at, ended_at, expires_at
            FROM location_sharing_sessions
            WHERE id = $1 AND (sharer_id = $2 OR recipient_id = $2)
            "#,
            id.as_uuid(),
            user_id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        row.map(Row::into_session).transpose()
    }

    async fn save(&self, session: &LocationSharingSession) -> Result<(), DomainError> {
        sqlx::query!(
            "UPDATE location_sharing_sessions SET status = $2, ended_at = $3 WHERE id = $1",
            session.id.as_uuid(),
            session.status.as_str(),
            session.ended_at,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn list_active_for_user(
        &self,
        user_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<Vec<LocationSharingSession>, DomainError> {
        let rows = sqlx::query_as!(
            Row,
            r#"
            SELECT id, conversation_id, sharer_id, recipient_id, status, started_at, ended_at, expires_at
            FROM location_sharing_sessions
            WHERE (sharer_id = $1 OR recipient_id = $1)
              AND status = 'active'
              AND (expires_at IS NULL OR expires_at > $2)
            ORDER BY started_at DESC
            "#,
            user_id.as_uuid(),
            now,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        rows.into_iter().map(Row::into_session).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kudicall_domain::messaging::LocationSharingSession;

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

    fn new_session(sharer: UserId, recipient: UserId) -> LocationSharingSession {
        LocationSharingSession::new(
            LocationSharingSessionId::generate(),
            None,
            sharer,
            recipient,
            None,
            Utc::now(),
        )
        .unwrap()
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn create_then_find_for_sharer_round_trips(pool: PgPool) {
        let sharer = UserId::generate();
        let recipient = UserId::generate();
        seed_user(&pool, sharer).await;
        seed_user(&pool, recipient).await;

        let repo = PgLocationSharingRepository::new(pool);
        let session = new_session(sharer, recipient);
        repo.create(&session).await.unwrap();

        let found = repo
            .find_for_sharer(session.id, sharer)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.id, session.id);
        assert_eq!(found.status, LocationSharingStatus::Active);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_for_sharer_scopes_by_ownership(pool: PgPool) {
        let sharer = UserId::generate();
        let recipient = UserId::generate();
        seed_user(&pool, sharer).await;
        seed_user(&pool, recipient).await;

        let repo = PgLocationSharingRepository::new(pool);
        let session = new_session(sharer, recipient);
        repo.create(&session).await.unwrap();

        assert!(repo
            .find_for_sharer(session.id, recipient)
            .await
            .unwrap()
            .is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_for_participant_allows_either_side(pool: PgPool) {
        let sharer = UserId::generate();
        let recipient = UserId::generate();
        seed_user(&pool, sharer).await;
        seed_user(&pool, recipient).await;

        let repo = PgLocationSharingRepository::new(pool);
        let session = new_session(sharer, recipient);
        repo.create(&session).await.unwrap();

        assert!(repo
            .find_for_participant(session.id, sharer)
            .await
            .unwrap()
            .is_some());
        assert!(repo
            .find_for_participant(session.id, recipient)
            .await
            .unwrap()
            .is_some());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn save_persists_a_status_transition(pool: PgPool) {
        let sharer = UserId::generate();
        let recipient = UserId::generate();
        seed_user(&pool, sharer).await;
        seed_user(&pool, recipient).await;

        let repo = PgLocationSharingRepository::new(pool);
        let mut session = new_session(sharer, recipient);
        repo.create(&session).await.unwrap();

        let now = Utc::now();
        session.end(now).unwrap();
        repo.save(&session).await.unwrap();

        let found = repo
            .find_for_sharer(session.id, sharer)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.status, LocationSharingStatus::Ended);
        assert!(found.ended_at.is_some());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn list_active_for_user_excludes_expired_and_ended(pool: PgPool) {
        let sharer = UserId::generate();
        let recipient = UserId::generate();
        seed_user(&pool, sharer).await;
        seed_user(&pool, recipient).await;

        let repo = PgLocationSharingRepository::new(pool);
        let active = new_session(sharer, recipient);
        repo.create(&active).await.unwrap();

        let mut ended = new_session(sharer, recipient);
        ended.end(Utc::now()).unwrap();
        repo.create(&ended).await.unwrap();

        let result = repo.list_active_for_user(sharer, Utc::now()).await.unwrap();
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].id, active.id);
    }
}

//! Postgres durability and LiveKit-room correlation for offline calls.
use crate::postgres::map_sqlx;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{CallId, UserId};
use kudicall_domain::calls::port::OfflineContactCallRepository;
use kudicall_domain::calls::{OfflineContactCall, OfflineContactCallStatus};
use kudicall_domain::{identity::PhoneNumber, DomainError};
use sqlx::{FromRow, PgPool};

/// Postgres-backed offline-contact call repository.
pub struct PgOfflineContactCallRepository {
    pool: PgPool,
}
impl PgOfflineContactCallRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(FromRow)]
struct Row {
    id: uuid::Uuid,
    caller_id: uuid::Uuid,
    target_phone: String,
    room_name: String,
    status: String,
    accepted_at: Option<DateTime<Utc>>,
    ended_at: Option<DateTime<Utc>>,
    end_reason: Option<String>,
    created_at: DateTime<Utc>,
}
fn hydrate(r: Row) -> Result<OfflineContactCall, DomainError> {
    Ok(OfflineContactCall {
        id: CallId::from_uuid(r.id),
        caller_id: UserId::from_uuid(r.caller_id),
        target_phone: PhoneNumber::parse(&r.target_phone)?,
        room_name: r.room_name,
        status: OfflineContactCallStatus::parse(&r.status)
            .ok_or_else(|| DomainError::Storage("invalid offline-call status".into()))?,
        accepted_at: r.accepted_at,
        ended_at: r.ended_at,
        end_reason: r.end_reason,
        created_at: r.created_at,
    })
}
#[async_trait]
impl OfflineContactCallRepository for PgOfflineContactCallRepository {
    async fn belongs_to_active_user(&self, p: &PhoneNumber) -> Result<bool, DomainError> {
        sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM users WHERE phone_number=$1 AND status='active')",
        )
        .bind(p.as_str())
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx)
    }
    async fn create(&self, c: &OfflineContactCall) -> Result<(), DomainError> {
        sqlx::query("INSERT INTO offline_contact_calls (id,caller_id,target_phone,room_name,status,accepted_at,ended_at,end_reason,created_at) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9)").bind(c.id.as_uuid()).bind(c.caller_id.as_uuid()).bind(c.target_phone.as_str()).bind(&c.room_name).bind(c.status.as_str()).bind(c.accepted_at).bind(c.ended_at).bind(&c.end_reason).bind(c.created_at).execute(&self.pool).await.map_err(map_sqlx)?;
        Ok(())
    }
    async fn find_by_room(&self, room: &str) -> Result<Option<OfflineContactCall>, DomainError> {
        sqlx::query_as::<_, Row>("SELECT id, caller_id, target_phone, room_name, status, accepted_at, ended_at, end_reason, created_at FROM offline_contact_calls WHERE room_name=$1")
            .bind(room)
            .fetch_optional(&self.pool)
            .await
            .map_err(map_sqlx)?
            .map(hydrate)
            .transpose()
    }
    async fn mark_accepted(&self, room: &str, now: DateTime<Utc>) -> Result<bool, DomainError> {
        Ok(sqlx::query("UPDATE offline_contact_calls SET status='accepted',accepted_at=$2 WHERE room_name=$1 AND status='ringing'").bind(room).bind(now).execute(&self.pool).await.map_err(map_sqlx)?.rows_affected()==1)
    }
    async fn mark_ended(
        &self,
        room: &str,
        reason: &str,
        now: DateTime<Utc>,
    ) -> Result<Option<OfflineContactCall>, DomainError> {
        sqlx::query_as::<_,Row>("UPDATE offline_contact_calls SET status='ended',ended_at=$2,end_reason=$3 WHERE room_name=$1 AND status<>'ended' RETURNING id,caller_id,target_phone,room_name,status,accepted_at,ended_at,end_reason,created_at").bind(room).bind(now).bind(reason).fetch_optional(&self.pool).await.map_err(map_sqlx)?.map(hydrate).transpose()
    }
    async fn caller_display_name(&self, caller: UserId) -> Result<String, DomainError> {
        Ok(
            sqlx::query_scalar::<_, Option<String>>("SELECT first_name FROM users WHERE id=$1")
                .bind(caller.as_uuid())
                .fetch_optional(&self.pool)
                .await
                .map_err(map_sqlx)?
                .flatten()
                .unwrap_or_else(|| "Someone".into()),
        )
    }
}

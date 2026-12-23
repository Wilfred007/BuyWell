//! Atomic Postgres persistence for mutually engaged store broadcasts.

use async_trait::async_trait;
use kudicall_common::{ConversationId, MessageId, StoreId, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::messaging::{
    BroadcastClaim, BroadcastDelivery, BroadcastReceipt, BroadcastRecipient, BroadcastWrite,
    ChatBroadcastRepository,
};
use serde_json::{json, Value};
use sqlx::{PgPool, Postgres, Row, Transaction};
use std::collections::HashSet;
use uuid::Uuid;

use crate::postgres::map_sqlx;

/// Postgres-backed [`ChatBroadcastRepository`].
pub struct PgChatBroadcastRepository {
    pool: PgPool,
}

impl PgChatBroadcastRepository {
    /// Wraps a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

async fn authorize_store<'e, E>(
    executor: E,
    store_id: StoreId,
    actor_id: UserId,
) -> Result<(), DomainError>
where
    E: sqlx::PgExecutor<'e>,
{
    let row = sqlx::query(
        r#"
        SELECT s.status,
               EXISTS (
                   SELECT 1 FROM store_team_members stm
                   WHERE stm.store_id = s.id AND stm.user_id = $2
               ) AS is_member
        FROM stores s
        WHERE s.id = $1
        "#,
    )
    .bind(store_id.as_uuid())
    .bind(actor_id.as_uuid())
    .fetch_optional(executor)
    .await
    .map_err(map_sqlx)?
    .ok_or(DomainError::StoreNotFound)?;

    let status: String = row.try_get("status").map_err(map_sqlx)?;
    if status != "active" {
        return Err(DomainError::StoreInactive);
    }
    let is_member: bool = row.try_get("is_member").map_err(map_sqlx)?;
    if !is_member {
        return Err(DomainError::NotAStoreTeamMember);
    }
    Ok(())
}

fn receipt_json(receipt: &BroadcastReceipt) -> Value {
    json!({
        "store_id": receipt.store_id.to_string(),
        "deliveries": receipt.deliveries.iter().map(|delivery| json!({
            "recipient_id": delivery.recipient_id.to_string(),
            "conversation_id": delivery.conversation_id.to_string(),
            "message_id": delivery.message_id.to_string(),
        })).collect::<Vec<_>>()
    })
}

fn parse_uuid_field(value: &Value, field: &str) -> Result<Uuid, DomainError> {
    value
        .get(field)
        .and_then(Value::as_str)
        .and_then(|raw| Uuid::parse_str(raw).ok())
        .ok_or_else(|| DomainError::Storage(format!("invalid broadcast receipt field: {field}")))
}

fn parse_receipt(value: Value) -> Result<BroadcastReceipt, DomainError> {
    let store_id = StoreId::from_uuid(parse_uuid_field(&value, "store_id")?);
    let deliveries = value
        .get("deliveries")
        .and_then(Value::as_array)
        .ok_or_else(|| DomainError::Storage("invalid broadcast receipt deliveries".to_owned()))?
        .iter()
        .map(|delivery| {
            Ok(BroadcastDelivery {
                recipient_id: UserId::from_uuid(parse_uuid_field(delivery, "recipient_id")?),
                conversation_id: ConversationId::from_uuid(parse_uuid_field(
                    delivery,
                    "conversation_id",
                )?),
                message_id: MessageId::from_uuid(parse_uuid_field(delivery, "message_id")?),
            })
        })
        .collect::<Result<Vec<_>, DomainError>>()?;
    Ok(BroadcastReceipt {
        store_id,
        deliveries,
    })
}

async fn delivery_is_eligible(
    tx: &mut Transaction<'_, Postgres>,
    store_id: StoreId,
    actor_id: UserId,
    delivery: &BroadcastDelivery,
) -> Result<bool, DomainError> {
    let eligible: bool = sqlx::query_scalar(
        r#"
        SELECT EXISTS (
            SELECT 1
            FROM conversations c
            JOIN conversation_participants customer
              ON customer.conversation_id = c.id AND customer.user_id = $3
            WHERE c.id = $2
              AND c.store_id = $1
              AND customer.user_id <> $4
              AND NOT EXISTS (
                  SELECT 1 FROM store_team_members customer_team
                  WHERE customer_team.store_id = c.store_id
                    AND customer_team.user_id = customer.user_id
              )
              AND EXISTS (
                  SELECT 1 FROM messages customer_message
                  WHERE customer_message.conversation_id = c.id
                    AND customer_message.sender_id = customer.user_id
              )
              AND EXISTS (
                  SELECT 1
                  FROM messages store_reply
                  JOIN store_team_members replying_member
                    ON replying_member.store_id = c.store_id
                   AND replying_member.user_id = store_reply.sender_id
                  WHERE store_reply.conversation_id = c.id
                    AND store_reply.sender_id <> customer.user_id
              )
        )
        "#,
    )
    .bind(store_id.as_uuid())
    .bind(delivery.conversation_id.as_uuid())
    .bind(delivery.recipient_id.as_uuid())
    .bind(actor_id.as_uuid())
    .fetch_one(&mut **tx)
    .await
    .map_err(map_sqlx)?;
    Ok(eligible)
}

#[async_trait]
impl ChatBroadcastRepository for PgChatBroadcastRepository {
    async fn list_eligible(
        &self,
        store_id: StoreId,
        actor_id: UserId,
        before: Option<UserId>,
        limit: u32,
    ) -> Result<Vec<BroadcastRecipient>, DomainError> {
        authorize_store(&self.pool, store_id, actor_id).await?;
        let rows = sqlx::query(
            r#"
            SELECT DISTINCT ON (customer.user_id)
                   customer.user_id, c.id AS conversation_id
            FROM conversations c
            JOIN conversation_participants customer ON customer.conversation_id = c.id
            WHERE c.store_id = $1
              AND customer.user_id <> $2
              AND ($3::uuid IS NULL OR customer.user_id > $3)
              AND NOT EXISTS (
                  SELECT 1 FROM store_team_members customer_team
                  WHERE customer_team.store_id = c.store_id
                    AND customer_team.user_id = customer.user_id
              )
              AND EXISTS (
                  SELECT 1 FROM messages customer_message
                  WHERE customer_message.conversation_id = c.id
                    AND customer_message.sender_id = customer.user_id
              )
              AND EXISTS (
                  SELECT 1
                  FROM messages store_reply
                  JOIN store_team_members replying_member
                    ON replying_member.store_id = c.store_id
                   AND replying_member.user_id = store_reply.sender_id
                  WHERE store_reply.conversation_id = c.id
                    AND store_reply.sender_id <> customer.user_id
              )
            ORDER BY customer.user_id ASC, c.updated_at DESC, c.id ASC
            LIMIT $4
            "#,
        )
        .bind(store_id.as_uuid())
        .bind(actor_id.as_uuid())
        .bind(before.map(|id| id.as_uuid()))
        .bind(i64::from(limit.clamp(1, 100)))
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        rows.into_iter()
            .map(|row| {
                Ok(BroadcastRecipient {
                    user_id: UserId::from_uuid(row.try_get("user_id").map_err(map_sqlx)?),
                    conversation_id: ConversationId::from_uuid(
                        row.try_get("conversation_id").map_err(map_sqlx)?,
                    ),
                })
            })
            .collect()
    }

    async fn send_atomic(&self, command: &BroadcastWrite) -> Result<BroadcastClaim, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;
        let claimed = sqlx::query_scalar::<_, Uuid>(
            r#"
            INSERT INTO chat_broadcast_idempotency
                (actor_id, idempotency_key, store_id, request_fingerprint)
            VALUES ($1, $2, $3, $4)
            ON CONFLICT (actor_id, idempotency_key) DO NOTHING
            RETURNING idempotency_key
            "#,
        )
        .bind(command.actor_id.as_uuid())
        .bind(command.idempotency_key.as_uuid())
        .bind(command.store_id.as_uuid())
        .bind(command.fingerprint.as_str())
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        if claimed.is_none() {
            let row = sqlx::query(
                r#"
                SELECT store_id, request_fingerprint, status, response_body
                FROM chat_broadcast_idempotency
                WHERE actor_id = $1 AND idempotency_key = $2
                FOR UPDATE
                "#,
            )
            .bind(command.actor_id.as_uuid())
            .bind(command.idempotency_key.as_uuid())
            .fetch_one(&mut *tx)
            .await
            .map_err(map_sqlx)?;
            let stored_store: Uuid = row.try_get("store_id").map_err(map_sqlx)?;
            let stored_fingerprint: String =
                row.try_get("request_fingerprint").map_err(map_sqlx)?;
            if stored_store != command.store_id.as_uuid()
                || stored_fingerprint != command.fingerprint.as_str()
            {
                return Ok(BroadcastClaim::Conflict);
            }
            let status: String = row.try_get("status").map_err(map_sqlx)?;
            return match status.as_str() {
                "in_progress" => Ok(BroadcastClaim::InProgress),
                "succeeded" => {
                    let response: Value = row.try_get("response_body").map_err(map_sqlx)?;
                    Ok(BroadcastClaim::Replayed(parse_receipt(response)?))
                }
                _ => Err(DomainError::Storage(
                    "unknown chat broadcast idempotency status".to_owned(),
                )),
            };
        }

        authorize_store(&mut *tx, command.store_id, command.actor_id).await?;
        if command.deliveries.is_empty() || command.deliveries.len() > 50 {
            return Err(DomainError::InvalidParticipants);
        }
        let mut recipients = HashSet::with_capacity(command.deliveries.len());
        for delivery in &command.deliveries {
            if delivery.recipient_id == command.actor_id
                || !recipients.insert(delivery.recipient_id)
                || !delivery_is_eligible(&mut tx, command.store_id, command.actor_id, delivery)
                    .await?
            {
                return Err(DomainError::ConversationNotFound);
            }
        }

        for delivery in &command.deliveries {
            sqlx::query(
                r#"
                INSERT INTO messages
                    (id, conversation_id, sender_id, message_kind, body, created_at)
                VALUES ($1, $2, $3, 'text', $4, $5)
                "#,
            )
            .bind(delivery.message_id.as_uuid())
            .bind(delivery.conversation_id.as_uuid())
            .bind(command.actor_id.as_uuid())
            .bind(command.body.as_str())
            .bind(command.created_at)
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;
        }

        let receipt = command.receipt();
        sqlx::query(
            r#"
            UPDATE chat_broadcast_idempotency
            SET status = 'succeeded', response_body = $3, updated_at = now()
            WHERE actor_id = $1 AND idempotency_key = $2 AND status = 'in_progress'
            "#,
        )
        .bind(command.actor_id.as_uuid())
        .bind(command.idempotency_key.as_uuid())
        .bind(receipt_json(&receipt))
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        tx.commit().await.map_err(map_sqlx)?;
        Ok(BroadcastClaim::Started)
    }
}

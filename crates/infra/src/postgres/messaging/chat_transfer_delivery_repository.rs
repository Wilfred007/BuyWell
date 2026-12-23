//! Atomic delivery of a committed ledger transfer into a chat timeline.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{ConversationId, MessageId, OutboxMessageId, UserId};
use kudicall_domain::messaging::{
    ChatTransferDeliveryRepository, ChatTransferPayload, Message, MessageBody, MessageKind,
};
use kudicall_domain::DomainError;
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::postgres::map_sqlx;

/// Postgres-backed chat transfer delivery.
pub struct PgChatTransferDeliveryRepository {
    pool: PgPool,
}

impl PgChatTransferDeliveryRepository {
    /// Wraps a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

async fn find_existing(
    tx: &mut Transaction<'_, Postgres>,
    transaction_id: Uuid,
) -> Result<Option<Message>, DomainError> {
    let row = sqlx::query(
        r#"
        SELECT m.id, m.conversation_id, m.sender_id, m.message_kind, m.body,
               m.reply_to_message_id, m.forwarded_from_message_id,
               m.edited_at, m.deleted_at, m.created_at
        FROM chat_transfer_messages transfer
        JOIN messages m ON m.id = transfer.message_id
        WHERE transfer.ledger_transaction_id = $1
        "#,
    )
    .bind(transaction_id)
    .fetch_optional(&mut **tx)
    .await
    .map_err(map_sqlx)?;

    row.map(|row| {
        let kind_raw: String = row.try_get("message_kind").map_err(map_sqlx)?;
        let kind = MessageKind::parse(&kind_raw)
            .ok_or_else(|| DomainError::Storage("invalid chat transfer message kind".into()))?;
        Ok(Message {
            id: MessageId::from_uuid(row.try_get("id").map_err(map_sqlx)?),
            conversation_id: ConversationId::from_uuid(
                row.try_get("conversation_id").map_err(map_sqlx)?,
            ),
            sender_id: UserId::from_uuid(row.try_get("sender_id").map_err(map_sqlx)?),
            kind,
            body: MessageBody::from_stored(row.try_get("body").map_err(map_sqlx)?),
            reply_to_message_id: row
                .try_get::<Option<Uuid>, _>("reply_to_message_id")
                .map_err(map_sqlx)?
                .map(MessageId::from_uuid),
            forwarded_from_message_id: row
                .try_get::<Option<Uuid>, _>("forwarded_from_message_id")
                .map_err(map_sqlx)?
                .map(MessageId::from_uuid),
            edited_at: row.try_get("edited_at").map_err(map_sqlx)?,
            deleted_at: row.try_get("deleted_at").map_err(map_sqlx)?,
            created_at: row.try_get("created_at").map_err(map_sqlx)?,
        })
    })
    .transpose()
}

#[async_trait]
impl ChatTransferDeliveryRepository for PgChatTransferDeliveryRepository {
    async fn deliver(
        &self,
        outbox_id: OutboxMessageId,
        payload: &ChatTransferPayload,
        at: DateTime<Utc>,
    ) -> Result<Message, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;
        let outbox =
            sqlx::query("SELECT kind, status::text AS status FROM outbox WHERE id = $1 FOR UPDATE")
                .bind(outbox_id.as_uuid())
                .fetch_optional(&mut *tx)
                .await
                .map_err(map_sqlx)?
                .ok_or_else(|| {
                    DomainError::Storage("chat transfer outbox row is missing".into())
                })?;
        let kind: String = outbox.try_get("kind").map_err(map_sqlx)?;
        let status: String = outbox.try_get("status").map_err(map_sqlx)?;
        if kind != "chat_transfer_message" {
            return Err(DomainError::Storage(
                "outbox row is not a chat transfer message".into(),
            ));
        }

        // Serializes duplicate workers for the same ledger transaction without
        // holding a table-level lock or relying on a failed unique insert.
        sqlx::query("SELECT pg_advisory_xact_lock(hashtextextended($1, 0))")
            .bind(payload.transaction_id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;

        if let Some(existing) = find_existing(&mut tx, payload.transaction_id.as_uuid()).await? {
            sqlx::query(
                r#"
                UPDATE outbox SET status = 'dispatched'::outbox_status,
                    dispatched_at = COALESCE(dispatched_at, $2),
                    attempts = attempts + CASE WHEN status = 'dispatched'::outbox_status THEN 0 ELSE 1 END
                WHERE id = $1
                "#,
            )
            .bind(outbox_id.as_uuid())
            .bind(at)
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;
            tx.commit().await.map_err(map_sqlx)?;
            return Ok(existing);
        }
        if status == "dispatched" {
            return Err(DomainError::Storage(
                "dispatched chat transfer has no timeline message".into(),
            ));
        }

        let mut message = Message::new(
            MessageId::generate(),
            payload.conversation_id,
            payload.sender_id,
            MessageBody::parse(&payload.transaction_id.to_string())?,
            at,
        );
        message.kind = MessageKind::MoneySent;
        sqlx::query(
            r#"
            INSERT INTO messages
                (id, conversation_id, sender_id, message_kind, body,
                 reply_to_message_id, forwarded_from_message_id, edited_at,
                 deleted_at, created_at)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)
            "#,
        )
        .bind(message.id.as_uuid())
        .bind(message.conversation_id.as_uuid())
        .bind(message.sender_id.as_uuid())
        .bind(message.kind.as_str())
        .bind(message.body.as_str())
        .bind(message.reply_to_message_id.map(|id| id.as_uuid()))
        .bind(message.forwarded_from_message_id.map(|id| id.as_uuid()))
        .bind(message.edited_at)
        .bind(message.deleted_at)
        .bind(message.created_at)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        sqlx::query(
            r#"
            INSERT INTO chat_transfer_messages
                (message_id, ledger_transaction_id, amount, currency, note)
            VALUES ($1,$2,$3,$4,$5)
            "#,
        )
        .bind(message.id.as_uuid())
        .bind(payload.transaction_id.as_uuid())
        .bind(payload.amount.amount())
        .bind(payload.amount.currency().code())
        .bind(payload.note.as_deref())
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        sqlx::query(
            r#"
            UPDATE outbox SET status = 'dispatched'::outbox_status,
                dispatched_at = $2, attempts = attempts + 1
            WHERE id = $1 AND status <> 'dispatched'::outbox_status
            "#,
        )
        .bind(outbox_id.as_uuid())
        .bind(at)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        tx.commit().await.map_err(map_sqlx)?;
        Ok(message)
    }
}

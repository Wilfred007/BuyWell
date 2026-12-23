//! Atomic Postgres persistence for chat payment requests.

use async_trait::async_trait;
use kudicall_common::{
    ConversationId, Currency, IdempotencyKey, MessageId, Money, PaymentRequestId, UserId,
};
use kudicall_domain::messaging::{
    ChatMoneyRepository, Message, MessageBody, MessageKind, RequestMoneyOutcome,
    RequestMoneyReceipt,
};
use kudicall_domain::wallet::entity::{PaymentRequest, PaymentRequestStatus};
use kudicall_domain::wallet::port::RequestFingerprint;
use kudicall_domain::DomainError;
use sqlx::{PgPool, Postgres, Row, Transaction};
use std::str::FromStr;
use uuid::Uuid;

use crate::postgres::map_sqlx;

/// Postgres-backed [`ChatMoneyRepository`].
pub struct PgChatMoneyRepository {
    pool: PgPool,
}

impl PgChatMoneyRepository {
    /// Wraps a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

async fn authorize_participants(
    tx: &mut Transaction<'_, Postgres>,
    conversation_id: ConversationId,
    requester_id: UserId,
    payer_id: UserId,
) -> Result<(), DomainError> {
    let participant_count: i64 = sqlx::query_scalar(
        r#"
        SELECT COUNT(*)
        FROM conversation_participants
        WHERE conversation_id = $1 AND user_id = ANY($2::uuid[])
        "#,
    )
    .bind(conversation_id.as_uuid())
    .bind(vec![requester_id.as_uuid(), payer_id.as_uuid()])
    .fetch_one(&mut **tx)
    .await
    .map_err(map_sqlx)?;
    if participant_count != 2 {
        return Err(DomainError::ConversationNotFound);
    }
    Ok(())
}

async fn load_receipt(
    tx: &mut Transaction<'_, Postgres>,
    requester_id: UserId,
    idempotency_key: IdempotencyKey,
) -> Result<RequestMoneyReceipt, DomainError> {
    let row = sqlx::query(
        r#"
        SELECT pr.id, pr.requester_id, pr.payer_id, pr.amount, pr.currency,
               pr.status, pr.note, pr.created_at,
               m.id AS message_id, m.conversation_id, m.sender_id,
               m.message_kind, m.body, m.reply_to_message_id,
               m.forwarded_from_message_id, m.edited_at, m.deleted_at,
               m.created_at AS message_created_at
        FROM payment_requests pr
        JOIN chat_payment_request_messages link ON link.payment_request_id = pr.id
        JOIN messages m ON m.id = link.message_id
        WHERE pr.requester_id = $1 AND pr.idempotency_key = $2
        "#,
    )
    .bind(requester_id.as_uuid())
    .bind(idempotency_key.as_uuid())
    .fetch_one(&mut **tx)
    .await
    .map_err(map_sqlx)?;

    let currency_raw: String = row.try_get("currency").map_err(map_sqlx)?;
    let currency = Currency::from_str(currency_raw.trim())
        .map_err(|_| DomainError::Storage("invalid payment request currency".to_owned()))?;
    let status_raw: String = row.try_get("status").map_err(map_sqlx)?;
    let status = PaymentRequestStatus::parse(&status_raw)
        .ok_or_else(|| DomainError::Storage("invalid payment request status".to_owned()))?;
    let kind_raw: String = row.try_get("message_kind").map_err(map_sqlx)?;
    let kind = MessageKind::parse(&kind_raw)
        .ok_or_else(|| DomainError::Storage("invalid payment request message kind".to_owned()))?;
    let body: String = row.try_get("body").map_err(map_sqlx)?;

    Ok(RequestMoneyReceipt {
        request: PaymentRequest {
            id: PaymentRequestId::from_uuid(row.try_get("id").map_err(map_sqlx)?),
            requester_id: UserId::from_uuid(row.try_get("requester_id").map_err(map_sqlx)?),
            payer_id: UserId::from_uuid(row.try_get("payer_id").map_err(map_sqlx)?),
            amount: Money::new(row.try_get("amount").map_err(map_sqlx)?, currency)?,
            status,
            created_at: row.try_get("created_at").map_err(map_sqlx)?,
        },
        message: Message {
            id: MessageId::from_uuid(row.try_get("message_id").map_err(map_sqlx)?),
            conversation_id: ConversationId::from_uuid(
                row.try_get("conversation_id").map_err(map_sqlx)?,
            ),
            sender_id: UserId::from_uuid(row.try_get("sender_id").map_err(map_sqlx)?),
            kind,
            body: MessageBody::from_stored(body),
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
            created_at: row.try_get("message_created_at").map_err(map_sqlx)?,
        },
        note: row.try_get("note").map_err(map_sqlx)?,
    })
}

#[async_trait]
impl ChatMoneyRepository for PgChatMoneyRepository {
    async fn create_request(
        &self,
        request: &PaymentRequest,
        message: &Message,
        note: Option<&str>,
        idempotency_key: IdempotencyKey,
        fingerprint: &RequestFingerprint,
    ) -> Result<RequestMoneyOutcome, DomainError> {
        if message.kind != MessageKind::MoneyRequest || message.sender_id != request.requester_id {
            return Err(DomainError::InvalidMessageKind);
        }
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;
        authorize_participants(
            &mut tx,
            message.conversation_id,
            request.requester_id,
            request.payer_id,
        )
        .await?;

        let inserted = sqlx::query_scalar::<_, Uuid>(
            r#"
            INSERT INTO payment_requests
                (id, requester_id, payer_id, amount, currency, status, note,
                 idempotency_key, request_fingerprint, created_at)
            VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10)
            ON CONFLICT (requester_id, idempotency_key) DO NOTHING
            RETURNING id
            "#,
        )
        .bind(request.id.as_uuid())
        .bind(request.requester_id.as_uuid())
        .bind(request.payer_id.as_uuid())
        .bind(request.amount.amount())
        .bind(request.amount.currency().to_string())
        .bind(request.status.as_str())
        .bind(note)
        .bind(idempotency_key.as_uuid())
        .bind(fingerprint.as_str())
        .bind(request.created_at)
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        if inserted.is_none() {
            let stored_fingerprint: String = sqlx::query_scalar(
                r#"
                SELECT request_fingerprint FROM payment_requests
                WHERE requester_id = $1 AND idempotency_key = $2
                FOR UPDATE
                "#,
            )
            .bind(request.requester_id.as_uuid())
            .bind(idempotency_key.as_uuid())
            .fetch_one(&mut *tx)
            .await
            .map_err(map_sqlx)?;
            if stored_fingerprint != fingerprint.as_str() {
                return Ok(RequestMoneyOutcome::Conflict);
            }
            let receipt = load_receipt(&mut tx, request.requester_id, idempotency_key).await?;
            tx.commit().await.map_err(map_sqlx)?;
            return Ok(RequestMoneyOutcome::Replayed(receipt));
        }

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
            "INSERT INTO chat_payment_request_messages (payment_request_id, message_id) \
             VALUES ($1,$2)",
        )
        .bind(request.id.as_uuid())
        .bind(message.id.as_uuid())
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        let receipt = RequestMoneyReceipt {
            request: request.clone(),
            message: message.clone(),
            note: note.map(str::to_owned),
        };
        tx.commit().await.map_err(map_sqlx)?;
        Ok(RequestMoneyOutcome::Created(receipt))
    }
}

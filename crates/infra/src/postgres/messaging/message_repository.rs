//! `PgMessageRepository`: the Postgres adapter for messages.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{
    ConversationId, Currency, LedgerTransactionId, MessageId, Money, PaymentRequestId, UserId,
};
use kudicall_domain::error::DomainError;
use kudicall_domain::messaging::{
    AudioWaveform, ImageDimensions, Message, MessageAttachment, MessageBody, MessageDetail,
    MessageKind, MessageMediaDetail, MessageReceipt, MessageRepository, MoneySentMessageDetail,
    PaymentRequestMessageDetail,
};
use kudicall_domain::wallet::entity::PaymentRequestStatus;
use sqlx::PgPool;
use std::str::FromStr;
use uuid::Uuid;

use crate::postgres::map_sqlx;

/// Postgres-backed [`MessageRepository`].
pub struct PgMessageRepository {
    pool: PgPool,
}

struct MessageDetailRow {
    id: Uuid,
    conversation_id: Uuid,
    sender_id: Uuid,
    message_kind: String,
    body: String,
    reply_to_message_id: Option<Uuid>,
    forwarded_from_message_id: Option<Uuid>,
    edited_at: Option<DateTime<Utc>>,
    deleted_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
    attachment_media_id: Option<Uuid>,
    attachment_display_name: Option<String>,
    attachment_audio_duration_ms: Option<i32>,
    attachment_caption: Option<String>,
    attachment_width: Option<i32>,
    attachment_height: Option<i32>,
    attachment_waveform: Option<Vec<i16>>,
    media_url: Option<String>,
    media_content_type: Option<String>,
    payment_request_id: Option<Uuid>,
    payment_request_amount: Option<rust_decimal::Decimal>,
    payment_request_currency: Option<String>,
    payment_request_status: Option<String>,
    payment_request_note: Option<String>,
    transfer_transaction_id: Option<Uuid>,
    transfer_amount: Option<rust_decimal::Decimal>,
    transfer_currency: Option<String>,
    transfer_note: Option<String>,
    receipt_delivered_at: Option<DateTime<Utc>>,
    receipt_read_at: Option<DateTime<Utc>>,
}

/// Rebuilds stored pixel dimensions. The table CHECK guarantees both are set
/// or both absent and in range, so anything else is corrupt storage.
fn stored_dimensions(
    width: Option<i32>,
    height: Option<i32>,
) -> Result<Option<ImageDimensions>, DomainError> {
    let corrupt = || DomainError::Storage("stored image attachment has bad dimensions".to_string());
    match (width, height) {
        (None, None) => Ok(None),
        (Some(width), Some(height)) => {
            let width = u32::try_from(width).map_err(|_| corrupt())?;
            let height = u32::try_from(height).map_err(|_| corrupt())?;
            ImageDimensions::new(width, height)
                .map(Some)
                .map_err(|_| corrupt())
        }
        _ => Err(corrupt()),
    }
}

/// Storage form of optional dimensions, as `(width, height)` columns.
fn dimension_columns(
    dimensions: Option<ImageDimensions>,
) -> Result<(Option<i32>, Option<i32>), DomainError> {
    let Some(dimensions) = dimensions else {
        return Ok((None, None));
    };
    let convert = |side: u32| {
        i32::try_from(side).map_err(|_| {
            DomainError::Storage("image dimension exceeds the storage limit".to_string())
        })
    };
    Ok((
        Some(convert(dimensions.width())?),
        Some(convert(dimensions.height())?),
    ))
}

fn to_detail(row: MessageDetailRow) -> Result<MessageDetail, DomainError> {
    let kind = MessageKind::parse(&row.message_kind)
        .ok_or_else(|| DomainError::Storage("unknown stored message kind".to_string()))?;
    let attachment = match row.attachment_media_id {
        Some(media_id) => Some(MessageAttachment {
            message_id: MessageId::from_uuid(row.id),
            media_id: kudicall_common::MediaId::from_uuid(media_id),
            display_name: row.attachment_display_name,
            audio_duration_ms: row
                .attachment_audio_duration_ms
                .map(u32::try_from)
                .transpose()
                .map_err(|_| {
                    DomainError::Storage(
                        "stored message attachment has a negative duration".to_string(),
                    )
                })?,
            caption: row.attachment_caption,
            dimensions: stored_dimensions(row.attachment_width, row.attachment_height)?,
            waveform: row
                .attachment_waveform
                .as_deref()
                .map(AudioWaveform::from_stored)
                .transpose()
                .map_err(|_| {
                    DomainError::Storage("stored audio attachment has a bad waveform".to_string())
                })?,
        }),
        None => None,
    };

    let media = match (row.media_url, row.media_content_type) {
        (Some(url), Some(mime_type)) => Some(MessageMediaDetail { url, mime_type }),
        (None, None) => None,
        _ => {
            return Err(DomainError::Storage(
                "stored message attachment has incomplete media metadata".to_string(),
            ));
        }
    };

    let payment_request = match (
        row.payment_request_id,
        row.payment_request_amount,
        row.payment_request_currency,
        row.payment_request_status,
    ) {
        (Some(id), Some(amount), Some(currency), Some(status)) => {
            let currency = Currency::from_str(currency.trim()).map_err(|_| {
                DomainError::Storage("stored payment request has invalid currency".to_string())
            })?;
            let status = PaymentRequestStatus::parse(&status).ok_or_else(|| {
                DomainError::Storage("stored payment request has invalid status".to_string())
            })?;
            Some(PaymentRequestMessageDetail {
                id: PaymentRequestId::from_uuid(id),
                amount: Money::new(amount, currency)?,
                status,
                note: row.payment_request_note,
            })
        }
        (None, None, None, None) => None,
        _ => {
            return Err(DomainError::Storage(
                "stored payment request projection is incomplete".to_string(),
            ));
        }
    };

    let money_sent = match (
        row.transfer_transaction_id,
        row.transfer_amount,
        row.transfer_currency,
    ) {
        (Some(transaction_id), Some(amount), Some(currency)) => {
            let currency = Currency::from_str(currency.trim()).map_err(|_| {
                DomainError::Storage("stored chat transfer has invalid currency".to_string())
            })?;
            Some(MoneySentMessageDetail {
                transaction_id: LedgerTransactionId::from_uuid(transaction_id),
                amount: Money::new(amount, currency)?,
                note: row.transfer_note,
            })
        }
        (None, None, None) => None,
        _ => {
            return Err(DomainError::Storage(
                "stored chat transfer projection is incomplete".to_string(),
            ));
        }
    };

    let row_receipt = row.receipt_delivered_at.map(|delivered_at| MessageReceipt {
        delivered_at,
        read_at: row.receipt_read_at,
    });

    Ok(MessageDetail {
        message: Message {
            id: MessageId::from_uuid(row.id),
            conversation_id: ConversationId::from_uuid(row.conversation_id),
            sender_id: UserId::from_uuid(row.sender_id),
            kind,
            body: MessageBody::from_stored(row.body),
            reply_to_message_id: row.reply_to_message_id.map(MessageId::from_uuid),
            forwarded_from_message_id: row.forwarded_from_message_id.map(MessageId::from_uuid),
            edited_at: row.edited_at,
            deleted_at: row.deleted_at,
            created_at: row.created_at,
        },
        attachment,
        media,
        payment_request,
        money_sent,
        product_card: None,
        receipt: row_receipt,
    })
}

impl PgMessageRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl MessageRepository for PgMessageRepository {
    async fn append(&self, message: &Message) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO messages
                (id, conversation_id, sender_id, message_kind, body,
                 reply_to_message_id, forwarded_from_message_id, edited_at,
                 deleted_at, created_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
            "#,
            message.id.as_uuid(),
            message.conversation_id.as_uuid(),
            message.sender_id.as_uuid(),
            message.kind.as_str(),
            message.body.as_str(),
            message.reply_to_message_id.map(|id| id.as_uuid()),
            message.forwarded_from_message_id.map(|id| id.as_uuid()),
            message.edited_at,
            message.deleted_at,
            message.created_at,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn append_with_attachment(
        &self,
        message: &Message,
        attachment: &MessageAttachment,
    ) -> Result<(), DomainError> {
        if attachment.message_id != message.id {
            return Err(DomainError::InvalidMessageRelation);
        }
        let audio_duration_ms = attachment
            .audio_duration_ms
            .map(i32::try_from)
            .transpose()
            .map_err(|_| {
                DomainError::Storage(
                    "message attachment duration exceeds the storage limit".to_string(),
                )
            })?;

        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;
        sqlx::query!(
            r#"
            INSERT INTO messages
                (id, conversation_id, sender_id, message_kind, body,
                 reply_to_message_id, forwarded_from_message_id, edited_at,
                 deleted_at, created_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
            "#,
            message.id.as_uuid(),
            message.conversation_id.as_uuid(),
            message.sender_id.as_uuid(),
            message.kind.as_str(),
            message.body.as_str(),
            message.reply_to_message_id.map(|id| id.as_uuid()),
            message.forwarded_from_message_id.map(|id| id.as_uuid()),
            message.edited_at,
            message.deleted_at,
            message.created_at,
        )
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        let (width, height) = dimension_columns(attachment.dimensions)?;
        let waveform = attachment.waveform.as_ref().map(AudioWaveform::to_stored);
        sqlx::query!(
            r#"
            INSERT INTO message_attachments
                (message_id, media_id, display_name, audio_duration_ms,
                 caption, width, height, waveform)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            "#,
            attachment.message_id.as_uuid(),
            attachment.media_id.as_uuid(),
            attachment.display_name,
            audio_duration_ms,
            attachment.caption,
            width,
            height,
            waveform.as_deref(),
        )
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        tx.commit().await.map_err(map_sqlx)?;
        Ok(())
    }

    async fn append_batch(
        &self,
        messages: &[(Message, Option<MessageAttachment>)],
    ) -> Result<(), DomainError> {
        for (message, attachment) in messages {
            if attachment
                .as_ref()
                .is_some_and(|attachment| attachment.message_id != message.id)
            {
                return Err(DomainError::InvalidMessageRelation);
            }
        }

        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;
        for (message, attachment) in messages {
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

            if let Some(attachment) = attachment {
                let audio_duration_ms = attachment
                    .audio_duration_ms
                    .map(i32::try_from)
                    .transpose()
                    .map_err(|_| {
                        DomainError::Storage(
                            "message attachment duration exceeds the storage limit".to_string(),
                        )
                    })?;
                let (width, height) = dimension_columns(attachment.dimensions)?;
                sqlx::query(
                    r#"
                    INSERT INTO message_attachments
                        (message_id, media_id, display_name, audio_duration_ms,
                         caption, width, height, waveform)
                    VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
                    "#,
                )
                .bind(attachment.message_id.as_uuid())
                .bind(attachment.media_id.as_uuid())
                .bind(&attachment.display_name)
                .bind(audio_duration_ms)
                .bind(&attachment.caption)
                .bind(width)
                .bind(height)
                .bind(attachment.waveform.as_ref().map(AudioWaveform::to_stored))
                .execute(&mut *tx)
                .await
                .map_err(map_sqlx)?;
            }
        }
        tx.commit().await.map_err(map_sqlx)?;
        Ok(())
    }

    async fn find_visible(
        &self,
        message_id: MessageId,
        actor_id: UserId,
    ) -> Result<Option<MessageDetail>, DomainError> {
        let row = sqlx::query_as!(
            MessageDetailRow,
            r#"
            SELECT
                m.id,
                m.conversation_id,
                m.sender_id,
                m.message_kind,
                m.body,
                m.reply_to_message_id,
                m.forwarded_from_message_id,
                m.edited_at,
                m.deleted_at,
                m.created_at,
                a.media_id AS "attachment_media_id?",
                a.display_name AS "attachment_display_name?",
                a.audio_duration_ms AS "attachment_audio_duration_ms?",
                a.caption AS "attachment_caption?",
                a.width AS "attachment_width?",
                a.height AS "attachment_height?",
                a.waveform AS "attachment_waveform?",
                media.url AS "media_url?",
                media.content_type AS "media_content_type?",
                pr.id AS "payment_request_id?",
                pr.amount AS "payment_request_amount?",
                pr.currency AS "payment_request_currency?",
                pr.status AS "payment_request_status?",
                pr.note AS "payment_request_note?",
                transfer.ledger_transaction_id AS "transfer_transaction_id?",
                transfer.amount AS "transfer_amount?",
                transfer.currency AS "transfer_currency?",
                transfer.note AS "transfer_note?",
                receipt.delivered_at AS "receipt_delivered_at?",
                receipt.read_at AS "receipt_read_at?"
            FROM messages m
            JOIN conversation_participants p
              ON p.conversation_id = m.conversation_id
             AND p.user_id = $2
            LEFT JOIN message_attachments a ON a.message_id = m.id
            LEFT JOIN media ON media.id = a.media_id
            LEFT JOIN chat_payment_request_messages pr_link ON pr_link.message_id = m.id
            LEFT JOIN payment_requests pr ON pr.id = pr_link.payment_request_id
            LEFT JOIN chat_transfer_messages transfer ON transfer.message_id = m.id
            LEFT JOIN message_receipts receipt ON receipt.message_id = m.id
            WHERE m.id = $1
            "#,
            message_id.as_uuid(),
            actor_id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        let mut details = row
            .map(to_detail)
            .transpose()?
            .into_iter()
            .collect::<Vec<_>>();
        super::product_card_repository::hydrate(&self.pool, &mut details).await?;
        Ok(details.into_iter().next())
    }

    async fn list_for_conversation(
        &self,
        conversation_id: ConversationId,
        before: Option<MessageId>,
        limit: u32,
    ) -> Result<Vec<MessageDetail>, DomainError> {
        let rows = match before {
            None => sqlx::query_as!(
                MessageDetailRow,
                r#"
                SELECT
                    m.id,
                    m.conversation_id,
                    m.sender_id,
                    m.message_kind,
                    m.body,
                    m.reply_to_message_id,
                    m.forwarded_from_message_id,
                    m.edited_at,
                    m.deleted_at,
                    m.created_at,
                    a.media_id AS "attachment_media_id?",
                    a.display_name AS "attachment_display_name?",
                    a.audio_duration_ms AS "attachment_audio_duration_ms?",
                a.caption AS "attachment_caption?",
                a.width AS "attachment_width?",
                a.height AS "attachment_height?",
                a.waveform AS "attachment_waveform?",
                    media.url AS "media_url?",
                    media.content_type AS "media_content_type?",
                    pr.id AS "payment_request_id?",
                    pr.amount AS "payment_request_amount?",
                    pr.currency AS "payment_request_currency?",
                    pr.status AS "payment_request_status?",
                    pr.note AS "payment_request_note?",
                    transfer.ledger_transaction_id AS "transfer_transaction_id?",
                    transfer.amount AS "transfer_amount?",
                    transfer.currency AS "transfer_currency?",
                    transfer.note AS "transfer_note?",
                    receipt.delivered_at AS "receipt_delivered_at?",
                    receipt.read_at AS "receipt_read_at?"
                FROM messages m
                LEFT JOIN message_attachments a ON a.message_id = m.id
                LEFT JOIN media ON media.id = a.media_id
                LEFT JOIN chat_payment_request_messages pr_link ON pr_link.message_id = m.id
                LEFT JOIN payment_requests pr ON pr.id = pr_link.payment_request_id
                LEFT JOIN chat_transfer_messages transfer ON transfer.message_id = m.id
                LEFT JOIN message_receipts receipt ON receipt.message_id = m.id
                WHERE m.conversation_id = $1
                ORDER BY m.created_at DESC, m.id DESC
                LIMIT $2
                "#,
                conversation_id.as_uuid(),
                i64::from(limit),
            )
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx)?,
            Some(before_id) => sqlx::query_as!(
                MessageDetailRow,
                r#"
                SELECT
                    m.id,
                    m.conversation_id,
                    m.sender_id,
                    m.message_kind,
                    m.body,
                    m.reply_to_message_id,
                    m.forwarded_from_message_id,
                    m.edited_at,
                    m.deleted_at,
                    m.created_at,
                    a.media_id AS "attachment_media_id?",
                    a.display_name AS "attachment_display_name?",
                    a.audio_duration_ms AS "attachment_audio_duration_ms?",
                a.caption AS "attachment_caption?",
                a.width AS "attachment_width?",
                a.height AS "attachment_height?",
                a.waveform AS "attachment_waveform?",
                    media.url AS "media_url?",
                    media.content_type AS "media_content_type?",
                    pr.id AS "payment_request_id?",
                    pr.amount AS "payment_request_amount?",
                    pr.currency AS "payment_request_currency?",
                    pr.status AS "payment_request_status?",
                    pr.note AS "payment_request_note?",
                    transfer.ledger_transaction_id AS "transfer_transaction_id?",
                    transfer.amount AS "transfer_amount?",
                    transfer.currency AS "transfer_currency?",
                    transfer.note AS "transfer_note?",
                    receipt.delivered_at AS "receipt_delivered_at?",
                    receipt.read_at AS "receipt_read_at?"
                FROM messages m
                JOIN (SELECT created_at, id FROM messages WHERE id = $3) AS cur ON TRUE
                LEFT JOIN message_attachments a ON a.message_id = m.id
                LEFT JOIN media ON media.id = a.media_id
                LEFT JOIN chat_payment_request_messages pr_link ON pr_link.message_id = m.id
                LEFT JOIN payment_requests pr ON pr.id = pr_link.payment_request_id
                LEFT JOIN chat_transfer_messages transfer ON transfer.message_id = m.id
                LEFT JOIN message_receipts receipt ON receipt.message_id = m.id
                WHERE m.conversation_id = $1
                  AND (m.created_at, m.id) < (cur.created_at, cur.id)
                ORDER BY m.created_at DESC, m.id DESC
                LIMIT $2
                "#,
                conversation_id.as_uuid(),
                i64::from(limit),
                before_id.as_uuid(),
            )
            .fetch_all(&self.pool)
            .await
            .map_err(map_sqlx)?,
        };

        let mut details = rows
            .into_iter()
            .map(to_detail)
            .collect::<Result<Vec<_>, _>>()?;
        super::product_card_repository::hydrate(&self.pool, &mut details).await?;
        Ok(details)
    }

    async fn edit_text(
        &self,
        message_id: MessageId,
        actor_id: UserId,
        replacement: MessageBody,
        edited_at: DateTime<Utc>,
    ) -> Result<MessageDetail, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;
        let current = sqlx::query!(
            "SELECT body, message_kind, edited_at, deleted_at FROM messages \
             WHERE id = $1 AND sender_id = $2 FOR UPDATE",
            message_id.as_uuid(),
            actor_id.as_uuid(),
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx)?
        .ok_or(DomainError::MessageNotFound)?;
        if current.message_kind != MessageKind::Text.as_str() {
            return Err(DomainError::InvalidMessageKind);
        }
        if current.deleted_at.is_some() {
            return Err(DomainError::MessageDeleted);
        }
        sqlx::query!(
            "INSERT INTO message_revisions (message_id, previous_body, previous_edited_at, replaced_at) VALUES ($1, $2, $3, $4)",
            message_id.as_uuid(), current.body, current.edited_at, edited_at,
        ).execute(&mut *tx).await.map_err(map_sqlx)?;
        sqlx::query!(
            "UPDATE messages SET body = $3, edited_at = $4 WHERE id = $1 AND sender_id = $2",
            message_id.as_uuid(),
            actor_id.as_uuid(),
            replacement.as_str(),
            edited_at,
        )
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        tx.commit().await.map_err(map_sqlx)?;
        self.find_visible(message_id, actor_id)
            .await?
            .ok_or(DomainError::MessageNotFound)
    }

    async fn soft_delete(
        &self,
        message_id: MessageId,
        actor_id: UserId,
        deleted_at: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        let result = sqlx::query!(
            "UPDATE messages SET deleted_at = COALESCE(deleted_at, $3) WHERE id = $1 AND sender_id = $2",
            message_id.as_uuid(), actor_id.as_uuid(), deleted_at,
        ).execute(&self.pool).await.map_err(map_sqlx)?;
        if result.rows_affected() == 0 {
            return Err(DomainError::MessageNotFound);
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{DateTime, Duration, Utc};
    use kudicall_common::MediaId;
    use kudicall_domain::messaging::Conversation;

    async fn insert_user(pool: &PgPool, id: UserId, phone: &str) {
        sqlx::query!(
            "INSERT INTO users (id, phone_number) VALUES ($1, $2)",
            id.as_uuid(),
            phone
        )
        .execute(pool)
        .await
        .unwrap();
    }

    fn t0() -> DateTime<Utc> {
        DateTime::from_timestamp(1_700_000_000, 0).unwrap()
    }

    async fn insert_direct_conversation(pool: &PgPool, a: UserId, b: UserId) -> ConversationId {
        let (conversation, participants) =
            Conversation::create_direct(kudicall_common::ConversationId::generate(), a, b, t0())
                .unwrap();
        sqlx::query!(
            "INSERT INTO conversations (id, kind, name, creator_id, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $5)",
            conversation.id.as_uuid(),
            conversation.kind.as_str(),
            None::<String>,
            conversation.creator_id.as_uuid(),
            conversation.created_at,
        )
        .execute(pool)
        .await
        .unwrap();
        for p in &participants {
            sqlx::query!(
                "INSERT INTO conversation_participants (conversation_id, user_id, joined_at) VALUES ($1, $2, $3)",
                p.conversation_id.as_uuid(),
                p.user_id.as_uuid(),
                p.joined_at,
            )
            .execute(pool)
            .await
            .unwrap();
        }
        conversation.id
    }

    async fn insert_ready_media(pool: &PgPool, id: MediaId, owner_id: UserId) {
        sqlx::query(
            "INSERT INTO media
             (id, owner_id, kind, status, content_type, provider_ref, url)
             VALUES ($1, $2, 'file', 'ready', 'application/pdf', $3, $4)",
        )
        .bind(id.as_uuid())
        .bind(owner_id.as_uuid())
        .bind(format!("messages/{id}"))
        .bind(format!("https://media.test/{id}"))
        .execute(pool)
        .await
        .unwrap();
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn typed_message_schema_rejects_unknown_kind(pool: PgPool) {
        let sender_id = UserId::generate();
        let other_id = UserId::generate();
        insert_user(&pool, sender_id, "+2348010000101").await;
        insert_user(&pool, other_id, "+2348010000102").await;
        let conversation_id = insert_direct_conversation(&pool, sender_id, other_id).await;

        let error = sqlx::query(
            "INSERT INTO messages
             (id, conversation_id, sender_id, body, message_kind)
             VALUES ($1, $2, $3, 'x', 'unknown')",
        )
        .bind(MessageId::generate().as_uuid())
        .bind(conversation_id.as_uuid())
        .bind(sender_id.as_uuid())
        .execute(&pool)
        .await
        .unwrap_err();

        assert_eq!(
            error
                .as_database_error()
                .and_then(|error| error.code())
                .as_deref(),
            Some("23514")
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn typed_message_schema_defaults_existing_text_writes_to_text(pool: PgPool) {
        let sender_id = UserId::generate();
        let other_id = UserId::generate();
        insert_user(&pool, sender_id, "+2348010000103").await;
        insert_user(&pool, other_id, "+2348010000104").await;
        let conversation_id = insert_direct_conversation(&pool, sender_id, other_id).await;
        let message_id = MessageId::generate();

        sqlx::query(
            "INSERT INTO messages (id, conversation_id, sender_id, body)
             VALUES ($1, $2, $3, 'legacy text')",
        )
        .bind(message_id.as_uuid())
        .bind(conversation_id.as_uuid())
        .bind(sender_id.as_uuid())
        .execute(&pool)
        .await
        .unwrap();

        let kind =
            sqlx::query_scalar::<_, String>("SELECT message_kind FROM messages WHERE id = $1")
                .bind(message_id.as_uuid())
                .fetch_one(&pool)
                .await
                .unwrap();

        assert_eq!(kind, "text");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn message_attachment_rejects_negative_audio_duration(pool: PgPool) {
        let sender_id = UserId::generate();
        let other_id = UserId::generate();
        insert_user(&pool, sender_id, "+2348010000105").await;
        insert_user(&pool, other_id, "+2348010000106").await;
        let conversation_id = insert_direct_conversation(&pool, sender_id, other_id).await;
        let message_id = MessageId::generate();
        let media_id = MediaId::generate();
        insert_ready_media(&pool, media_id, sender_id).await;
        sqlx::query(
            "INSERT INTO messages (id, conversation_id, sender_id, body)
             VALUES ($1, $2, $3, 'audio')",
        )
        .bind(message_id.as_uuid())
        .bind(conversation_id.as_uuid())
        .bind(sender_id.as_uuid())
        .execute(&pool)
        .await
        .unwrap();

        let error = sqlx::query(
            "INSERT INTO message_attachments (message_id, media_id, audio_duration_ms)
             VALUES ($1, $2, -1)",
        )
        .bind(message_id.as_uuid())
        .bind(media_id.as_uuid())
        .execute(&pool)
        .await
        .unwrap_err();

        assert_eq!(
            error
                .as_database_error()
                .and_then(|error| error.code())
                .as_deref(),
            Some("23514")
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn image_attachment_round_trips_caption_and_dimensions(pool: PgPool) {
        let a = UserId::generate();
        let b = UserId::generate();
        insert_user(&pool, a, "+2348010000221").await;
        insert_user(&pool, b, "+2348010000222").await;
        let conversation_id = insert_direct_conversation(&pool, a, b).await;
        let media_id = MediaId::generate();
        insert_ready_media(&pool, media_id, a).await;
        let repo = PgMessageRepository::new(pool);

        let mut message = Message::new(
            MessageId::generate(),
            conversation_id,
            a,
            MessageBody::parse("image").unwrap(),
            t0(),
        );
        message.kind = MessageKind::Image;
        let attachment = MessageAttachment {
            message_id: message.id,
            media_id,
            display_name: None,
            audio_duration_ms: None,
            caption: Some("Lagos at dusk".to_string()),
            dimensions: Some(kudicall_domain::messaging::ImageDimensions::new(800, 600).unwrap()),
            waveform: None,
        };

        repo.append_with_attachment(&message, &attachment)
            .await
            .unwrap();

        let found = repo.find_visible(message.id, a).await.unwrap().unwrap();
        assert_eq!(found.message.kind, MessageKind::Image);
        assert_eq!(found.attachment, Some(attachment.clone()));
        let page = repo
            .list_for_conversation(conversation_id, None, 50)
            .await
            .unwrap();
        assert_eq!(page[0].attachment, Some(attachment));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn audio_attachment_round_trips_its_waveform(pool: PgPool) {
        let a = UserId::generate();
        let b = UserId::generate();
        insert_user(&pool, a, "+2348010000231").await;
        insert_user(&pool, b, "+2348010000232").await;
        let conversation_id = insert_direct_conversation(&pool, a, b).await;
        let media_id = MediaId::generate();
        insert_ready_media(&pool, media_id, a).await;
        let repo = PgMessageRepository::new(pool);
        let mut message = Message::new(
            MessageId::generate(),
            conversation_id,
            a,
            MessageBody::parse("audio").unwrap(),
            t0(),
        );
        message.kind = MessageKind::Audio;
        let attachment = MessageAttachment {
            message_id: message.id,
            media_id,
            display_name: None,
            audio_duration_ms: Some(3_000),
            caption: None,
            dimensions: None,
            waveform: Some(AudioWaveform::new(vec![0, 12, 255, 128, 7]).unwrap()),
        };

        repo.append_with_attachment(&message, &attachment)
            .await
            .unwrap();

        let found = repo.find_visible(message.id, a).await.unwrap().unwrap();
        assert_eq!(found.attachment, Some(attachment.clone()));
        let page = repo
            .list_for_conversation(conversation_id, None, 50)
            .await
            .unwrap();
        assert_eq!(page[0].attachment, Some(attachment));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn batch_append_persists_the_waveform(pool: PgPool) {
        let a = UserId::generate();
        let b = UserId::generate();
        insert_user(&pool, a, "+2348010000233").await;
        insert_user(&pool, b, "+2348010000234").await;
        let conversation_id = insert_direct_conversation(&pool, a, b).await;
        let media_id = MediaId::generate();
        insert_ready_media(&pool, media_id, a).await;
        let mut message = Message::new(
            MessageId::generate(),
            conversation_id,
            a,
            MessageBody::parse("audio").unwrap(),
            t0(),
        );
        message.kind = MessageKind::Audio;
        let attachment = MessageAttachment {
            message_id: message.id,
            media_id,
            display_name: None,
            audio_duration_ms: None,
            caption: None,
            dimensions: None,
            waveform: Some(AudioWaveform::new(vec![1, 2, 3]).unwrap()),
        };
        let repo = PgMessageRepository::new(pool);

        repo.append_batch(&[(message.clone(), Some(attachment.clone()))])
            .await
            .unwrap();

        let found = repo.find_visible(message.id, a).await.unwrap().unwrap();
        assert_eq!(found.attachment, Some(attachment));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn waveform_check_rejects_empty_oversized_and_out_of_range_arrays(pool: PgPool) {
        let a = UserId::generate();
        let b = UserId::generate();
        insert_user(&pool, a, "+2348010000235").await;
        insert_user(&pool, b, "+2348010000236").await;
        let conversation_id = insert_direct_conversation(&pool, a, b).await;
        let media_id = MediaId::generate();
        insert_ready_media(&pool, media_id, a).await;

        let too_long = vec![1i16; 129];
        for bad in [vec![], too_long, vec![256i16], vec![-1i16]] {
            let message_id = MessageId::generate();
            sqlx::query(
                "INSERT INTO messages (id, conversation_id, sender_id, message_kind, body)
                 VALUES ($1, $2, $3, 'audio', 'audio')",
            )
            .bind(message_id.as_uuid())
            .bind(conversation_id.as_uuid())
            .bind(a.as_uuid())
            .execute(&pool)
            .await
            .unwrap();

            let error = sqlx::query(
                "INSERT INTO message_attachments (message_id, media_id, waveform)
                 VALUES ($1, $2, $3)",
            )
            .bind(message_id.as_uuid())
            .bind(media_id.as_uuid())
            .bind(&bad)
            .execute(&pool)
            .await
            .unwrap_err();

            assert_eq!(
                error
                    .as_database_error()
                    .and_then(|error| error.code())
                    .as_deref(),
                Some("23514"),
                "waveform {bad:?}"
            );
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn batch_append_persists_caption_and_dimensions(pool: PgPool) {
        let a = UserId::generate();
        let b = UserId::generate();
        insert_user(&pool, a, "+2348010000223").await;
        insert_user(&pool, b, "+2348010000224").await;
        let conversation_id = insert_direct_conversation(&pool, a, b).await;
        let media_id = MediaId::generate();
        insert_ready_media(&pool, media_id, a).await;
        let mut message = Message::new(
            MessageId::generate(),
            conversation_id,
            a,
            MessageBody::parse("image").unwrap(),
            t0(),
        );
        message.kind = MessageKind::Image;
        let attachment = MessageAttachment {
            message_id: message.id,
            media_id,
            display_name: None,
            audio_duration_ms: None,
            caption: Some("forwarded".to_string()),
            dimensions: Some(kudicall_domain::messaging::ImageDimensions::new(10, 20).unwrap()),
            waveform: None,
        };
        let repo = PgMessageRepository::new(pool);

        repo.append_batch(&[(message.clone(), Some(attachment.clone()))])
            .await
            .unwrap();

        let found = repo.find_visible(message.id, a).await.unwrap().unwrap();
        assert_eq!(found.attachment, Some(attachment));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn attachment_dimensions_check_rejects_half_or_out_of_range_sizes(pool: PgPool) {
        let a = UserId::generate();
        let b = UserId::generate();
        insert_user(&pool, a, "+2348010000225").await;
        insert_user(&pool, b, "+2348010000226").await;
        let conversation_id = insert_direct_conversation(&pool, a, b).await;
        let media_id = MediaId::generate();
        insert_ready_media(&pool, media_id, a).await;

        for (width, height) in [
            (Some(10), None),
            (None, Some(10)),
            (Some(0), Some(10)),
            (Some(10), Some(0)),
            (Some(16385), Some(10)),
        ] {
            let message_id = MessageId::generate();
            sqlx::query(
                "INSERT INTO messages (id, conversation_id, sender_id, message_kind, body)
                 VALUES ($1, $2, $3, 'image', 'image')",
            )
            .bind(message_id.as_uuid())
            .bind(conversation_id.as_uuid())
            .bind(a.as_uuid())
            .execute(&pool)
            .await
            .expect("the image kind must be allowed by messages_kind_check");

            let error = sqlx::query(
                "INSERT INTO message_attachments (message_id, media_id, width, height)
                 VALUES ($1, $2, $3, $4)",
            )
            .bind(message_id.as_uuid())
            .bind(media_id.as_uuid())
            .bind(width)
            .bind(height)
            .execute(&pool)
            .await
            .unwrap_err();

            assert_eq!(
                error
                    .as_database_error()
                    .and_then(|error| error.code())
                    .as_deref(),
                Some("23514"),
                "width {width:?} height {height:?}"
            );
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn append_then_list_round_trips_typed_text(pool: PgPool) {
        let a = UserId::generate();
        let b = UserId::generate();
        insert_user(&pool, a, "+2348010000001").await;
        insert_user(&pool, b, "+2348010000002").await;
        let conversation_id = insert_direct_conversation(&pool, a, b).await;
        let repo = PgMessageRepository::new(pool);

        let message = Message::new(
            MessageId::generate(),
            conversation_id,
            a,
            MessageBody::parse("hello").unwrap(),
            t0(),
        );
        repo.append(&message).await.unwrap();

        let page = repo
            .list_for_conversation(conversation_id, None, 50)
            .await
            .unwrap();

        assert_eq!(page.len(), 1);
        assert_eq!(page[0].message.kind.as_str(), "text");
        assert_eq!(page[0].message.body.as_str(), "hello");
        assert_eq!(page[0].attachment, None);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn append_with_attachment_round_trips_audio_metadata(pool: PgPool) {
        let a = UserId::generate();
        let b = UserId::generate();
        insert_user(&pool, a, "+2348010000201").await;
        insert_user(&pool, b, "+2348010000202").await;
        let conversation_id = insert_direct_conversation(&pool, a, b).await;
        let media_id = MediaId::generate();
        insert_ready_media(&pool, media_id, a).await;
        let repo = PgMessageRepository::new(pool);

        let mut message = Message::new(
            MessageId::generate(),
            conversation_id,
            a,
            MessageBody::parse("audio message").unwrap(),
            t0(),
        );
        message.kind = kudicall_domain::messaging::MessageKind::Audio;
        let attachment = kudicall_domain::messaging::MessageAttachment {
            message_id: message.id,
            media_id,
            display_name: Some("voice-note.m4a".to_string()),
            audio_duration_ms: Some(12_345),
            caption: None,
            dimensions: None,
            waveform: None,
        };

        repo.append_with_attachment(&message, &attachment)
            .await
            .unwrap();

        let found = repo.find_visible(message.id, a).await.unwrap().unwrap();
        assert_eq!(found.message, message);
        assert_eq!(found.attachment, Some(attachment));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn batch_append_rolls_back_every_message_when_one_attachment_fails(pool: PgPool) {
        let a = UserId::generate();
        let b = UserId::generate();
        insert_user(&pool, a, "+2348010000211").await;
        insert_user(&pool, b, "+2348010000212").await;
        let conversation_id = insert_direct_conversation(&pool, a, b).await;
        let first = Message::new(
            MessageId::generate(),
            conversation_id,
            a,
            MessageBody::parse("first").unwrap(),
            t0(),
        );
        let mut second = Message::new(
            MessageId::generate(),
            conversation_id,
            a,
            MessageBody::parse("second").unwrap(),
            t0(),
        );
        second.kind = MessageKind::File;
        let attachment = MessageAttachment {
            message_id: second.id,
            media_id: MediaId::generate(),
            display_name: Some("missing.pdf".to_string()),
            audio_duration_ms: None,
            caption: None,
            dimensions: None,
            waveform: None,
        };
        let repo = PgMessageRepository::new(pool.clone());

        assert!(repo
            .append_batch(&[(first, None), (second, Some(attachment))])
            .await
            .is_err());

        let messages: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM messages")
            .fetch_one(&pool)
            .await
            .unwrap();
        let attachments: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM message_attachments")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!((messages, attachments), (0, 0));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn deleted_message_projection_retains_audit_envelope(pool: PgPool) {
        let a = UserId::generate();
        let b = UserId::generate();
        insert_user(&pool, a, "+2348010000203").await;
        insert_user(&pool, b, "+2348010000204").await;
        let conversation_id = insert_direct_conversation(&pool, a, b).await;
        let repo = PgMessageRepository::new(pool);
        let deleted_at = t0() + Duration::minutes(1);
        let mut message = Message::new(
            MessageId::generate(),
            conversation_id,
            a,
            MessageBody::parse("retained for audit").unwrap(),
            t0(),
        );
        message.deleted_at = Some(deleted_at);

        repo.append(&message).await.unwrap();

        let found = repo.find_visible(message.id, b).await.unwrap().unwrap();
        assert_eq!(found.message.id, message.id);
        assert_eq!(found.message.sender_id, a);
        assert_eq!(found.message.deleted_at, Some(deleted_at));
        assert_eq!(found.message.body.as_str(), "retained for audit");
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_visible_is_scoped_to_conversation_participants(pool: PgPool) {
        let a = UserId::generate();
        let b = UserId::generate();
        let stranger = UserId::generate();
        insert_user(&pool, a, "+2348010000205").await;
        insert_user(&pool, b, "+2348010000206").await;
        insert_user(&pool, stranger, "+2348010000207").await;
        let conversation_id = insert_direct_conversation(&pool, a, b).await;
        let repo = PgMessageRepository::new(pool);
        let message = Message::new(
            MessageId::generate(),
            conversation_id,
            a,
            MessageBody::parse("participant only").unwrap(),
            t0(),
        );
        repo.append(&message).await.unwrap();

        assert!(repo.find_visible(message.id, a).await.unwrap().is_some());
        assert!(repo.find_visible(message.id, b).await.unwrap().is_some());
        assert_eq!(repo.find_visible(message.id, stranger).await.unwrap(), None);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn keyset_pagination_covers_every_message_exactly_once_in_order(pool: PgPool) {
        let a = UserId::generate();
        let b = UserId::generate();
        insert_user(&pool, a, "+2348010000001").await;
        insert_user(&pool, b, "+2348010000002").await;
        let conversation_id = insert_direct_conversation(&pool, a, b).await;
        let repo = PgMessageRepository::new(pool);

        for i in 0..25 {
            let message = Message::new(
                MessageId::generate(),
                conversation_id,
                a,
                MessageBody::parse(&format!("message {i}")).unwrap(),
                t0() + Duration::seconds(i),
            );
            repo.append(&message).await.unwrap();
        }

        let mut all = Vec::new();
        let mut before = None;
        loop {
            let page = repo
                .list_for_conversation(conversation_id, before, 10)
                .await
                .unwrap();
            if page.is_empty() {
                break;
            }
            before = Some(page.last().unwrap().message.id);
            all.extend(page);
        }

        assert_eq!(all.len(), 25);
        assert_eq!(all[0].message.body.as_str(), "message 24");
        assert_eq!(all[24].message.body.as_str(), "message 0");

        // Compare against one unpaginated query to prove the same order.
        let single_page = repo
            .list_for_conversation(conversation_id, None, 100)
            .await
            .unwrap();
        let paged_bodies: Vec<&str> = all.iter().map(|d| d.message.body.as_str()).collect();
        let single_bodies: Vec<&str> = single_page
            .iter()
            .map(|d| d.message.body.as_str())
            .collect();
        assert_eq!(paged_bodies, single_bodies);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn edit_retains_revision_and_delete_is_idempotent(pool: PgPool) {
        let sender = UserId::generate();
        let other = UserId::generate();
        insert_user(&pool, sender, "+2348012311201").await;
        insert_user(&pool, other, "+2348012311202").await;
        let conversation_id = insert_direct_conversation(&pool, sender, other).await;
        let repository = PgMessageRepository::new(pool.clone());
        let message = Message::new(
            MessageId::generate(),
            conversation_id,
            sender,
            MessageBody::parse("original").unwrap(),
            t0(),
        );
        repository.append(&message).await.unwrap();

        assert_eq!(
            repository
                .edit_text(
                    message.id,
                    other,
                    MessageBody::parse("stolen").unwrap(),
                    t0()
                )
                .await
                .unwrap_err(),
            DomainError::MessageNotFound
        );
        let edited = repository
            .edit_text(
                message.id,
                sender,
                MessageBody::parse("replacement").unwrap(),
                t0() + Duration::minutes(1),
            )
            .await
            .unwrap();
        assert_eq!(edited.message.body.as_str(), "replacement");
        let revision = sqlx::query!(
            "SELECT previous_body FROM message_revisions WHERE message_id = $1",
            message.id.as_uuid()
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(revision.previous_body, "original");

        repository
            .soft_delete(message.id, sender, t0() + Duration::minutes(2))
            .await
            .unwrap();
        repository
            .soft_delete(message.id, sender, t0() + Duration::minutes(3))
            .await
            .unwrap();
        let retained = sqlx::query!(
            "SELECT body, deleted_at FROM messages WHERE id = $1",
            message.id.as_uuid()
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(retained.body, "replacement");
        assert_eq!(retained.deleted_at, Some(t0() + Duration::minutes(2)));
    }
}

#[cfg(test)]
mod receipt_projection_tests {
    use super::*;
    use crate::postgres::messaging::receipt_repository::fixture::Fixture;
    use crate::postgres::messaging::PgReceiptRepository;
    use kudicall_domain::messaging::ReceiptRepository;

    #[sqlx::test(migrations = "../../migrations")]
    async fn history_carries_each_messages_own_receipt(pool: PgPool) {
        let f = Fixture::new(pool.clone()).await;
        let acked = f.send(f.conversation, f.a, 1).await;
        let unacked = f.send(f.conversation, f.a, 2).await;
        PgReceiptRepository::new(pool.clone())
            .acknowledge_delivery(f.conversation, f.b, &[acked], f.at(5))
            .await
            .unwrap();
        let repo = PgMessageRepository::new(pool);

        let page = repo
            .list_for_conversation(f.conversation, None, 50)
            .await
            .unwrap();

        let by_id = |id| page.iter().find(|d| d.message.id == id).unwrap();
        let receipt = by_id(acked).receipt.expect("acked message has a receipt");
        assert_eq!(receipt.delivered_at, f.at(5));
        assert_eq!(receipt.read_at, None);
        assert!(by_id(unacked).receipt.is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn older_page_and_single_lookup_also_carry_receipts(pool: PgPool) {
        let f = Fixture::new(pool.clone()).await;
        let older = f.send(f.conversation, f.a, 1).await;
        let newer = f.send(f.conversation, f.a, 2).await;
        PgReceiptRepository::new(pool.clone())
            .acknowledge_delivery(f.conversation, f.b, &[older], f.at(5))
            .await
            .unwrap();
        let repo = PgMessageRepository::new(pool);

        let before = repo
            .list_for_conversation(f.conversation, Some(newer), 50)
            .await
            .unwrap();
        let single = repo.find_visible(older, f.a).await.unwrap().unwrap();

        assert_eq!(before.len(), 1);
        assert_eq!(before[0].receipt.unwrap().delivered_at, f.at(5));
        assert_eq!(single.receipt.unwrap().delivered_at, f.at(5));
    }
}

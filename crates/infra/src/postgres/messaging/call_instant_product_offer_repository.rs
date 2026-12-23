//! Postgres persistence for call-presented instant-product offers.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{
    CallId, CallInstantProductOfferId, ConversationId, MessageId, ProductId, StoreId, UserId,
};
use kudicall_domain::error::DomainError;
use kudicall_domain::messaging::{
    CallInstantProductOffer, CallInstantProductOfferRepository, InstantProductContext,
    InstantProductOfferStatus,
};
use sqlx::{FromRow, PgPool};

use crate::postgres::map_sqlx;

/// Postgres-backed offer repository.
pub struct PgCallInstantProductOfferRepository {
    pool: PgPool,
}

impl PgCallInstantProductOfferRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[derive(FromRow)]
struct OfferRow {
    id: uuid::Uuid,
    message_id: uuid::Uuid,
    context_kind: String,
    context_id: uuid::Uuid,
    store_id: uuid::Uuid,
    product_id: uuid::Uuid,
    sender_id: uuid::Uuid,
    recipient_id: uuid::Uuid,
    status: String,
    response_note: Option<String>,
    responded_at: Option<DateTime<Utc>>,
    created_at: DateTime<Utc>,
}

fn hydrate(row: OfferRow) -> Result<CallInstantProductOffer, DomainError> {
    let context = match row.context_kind.as_str() {
        "call" => InstantProductContext::Call(CallId::from_uuid(row.context_id)),
        "conversation" => {
            InstantProductContext::Conversation(ConversationId::from_uuid(row.context_id))
        }
        other => {
            return Err(DomainError::Storage(format!(
                "unknown instant-product context {other:?}"
            )))
        }
    };
    let status = InstantProductOfferStatus::parse(&row.status).ok_or_else(|| {
        DomainError::Storage(format!("unknown instant-product status {:?}", row.status))
    })?;
    Ok(CallInstantProductOffer {
        id: CallInstantProductOfferId::from_uuid(row.id),
        message_id: MessageId::from_uuid(row.message_id),
        context,
        store_id: StoreId::from_uuid(row.store_id),
        product_id: ProductId::from_uuid(row.product_id),
        sender_id: UserId::from_uuid(row.sender_id),
        recipient_id: UserId::from_uuid(row.recipient_id),
        status,
        response_note: row.response_note,
        responded_at: row.responded_at,
        created_at: row.created_at,
    })
}

fn context_columns(context: InstantProductContext) -> (&'static str, uuid::Uuid) {
    match context {
        InstantProductContext::Call(id) => ("call", id.as_uuid()),
        InstantProductContext::Conversation(id) => ("conversation", id.as_uuid()),
    }
}

#[async_trait]
impl CallInstantProductOfferRepository for PgCallInstantProductOfferRepository {
    async fn create(&self, offer: &CallInstantProductOffer) -> Result<(), DomainError> {
        let (context_kind, context_id) = context_columns(offer.context);
        sqlx::query(
            r#"INSERT INTO call_instant_product_offers (
                id, message_id, context_kind, context_id, store_id, product_id,
                sender_id, recipient_id, status, response_note, responded_at, created_at
            ) VALUES ($1,$2,$3,$4,$5,$6,$7,$8,$9,$10,$11,$12)"#,
        )
        .bind(offer.id.as_uuid())
        .bind(offer.message_id.as_uuid())
        .bind(context_kind)
        .bind(context_id)
        .bind(offer.store_id.as_uuid())
        .bind(offer.product_id.as_uuid())
        .bind(offer.sender_id.as_uuid())
        .bind(offer.recipient_id.as_uuid())
        .bind(offer.status.as_str())
        .bind(&offer.response_note)
        .bind(offer.responded_at)
        .bind(offer.created_at)
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn find_by_message_id(
        &self,
        message_id: MessageId,
    ) -> Result<Option<CallInstantProductOffer>, DomainError> {
        sqlx::query_as::<_, OfferRow>("SELECT id, message_id, context_kind, context_id, store_id, product_id, sender_id, recipient_id, status, response_note, responded_at, created_at FROM call_instant_product_offers WHERE message_id = $1")
            .bind(message_id.as_uuid())
            .fetch_optional(&self.pool)
            .await
            .map_err(map_sqlx)?
            .map(hydrate)
            .transpose()
    }

    async fn respond(
        &self,
        message_id: MessageId,
        actor: UserId,
        response: InstantProductOfferStatus,
        note: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<CallInstantProductOffer, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;
        let row = sqlx::query_as::<_, OfferRow>("SELECT id, message_id, context_kind, context_id, store_id, product_id, sender_id, recipient_id, status, response_note, responded_at, created_at FROM call_instant_product_offers WHERE message_id = $1 FOR UPDATE")
            .bind(message_id.as_uuid())
            .fetch_optional(&mut *tx)
            .await
            .map_err(map_sqlx)?
            .ok_or(DomainError::CallInstantProductOfferNotFound)?;
        let mut offer = hydrate(row)?;
        offer.respond(actor, response, note, now)?;
        sqlx::query(
            "UPDATE call_instant_product_offers SET status = $2, response_note = $3, responded_at = $4 WHERE message_id = $1",
        )
        .bind(message_id.as_uuid())
        .bind(offer.status.as_str())
        .bind(&offer.response_note)
        .bind(offer.responded_at)
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        tx.commit().await.map_err(map_sqlx)?;
        Ok(offer)
    }
}

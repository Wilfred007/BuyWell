//! `PgInstantServiceOfferRepository`: the Postgres adapter for instant
//! service offers.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{ConversationId, Currency, InstantServiceOfferId, Money, StoreId, UserId};
use kudicall_domain::commerce::Price;
use kudicall_domain::error::DomainError;
use kudicall_domain::messaging::value_object::OfferStatus;
use kudicall_domain::messaging::{InstantServiceOffer, InstantServiceOfferRepository};
use rust_decimal::Decimal;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

fn parse_status(raw: &str) -> Result<OfferStatus, DomainError> {
    OfferStatus::parse(raw)
        .ok_or_else(|| DomainError::Storage(format!("unknown offer status: {raw}")))
}

struct Row {
    id: uuid::Uuid,
    conversation_id: uuid::Uuid,
    store_id: uuid::Uuid,
    created_by_user_id: uuid::Uuid,
    service_name: String,
    description: Option<String>,
    price_amount: Decimal,
    status: String,
    responded_at: Option<DateTime<Utc>>,
    response_note: Option<String>,
    expires_at: DateTime<Utc>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl Row {
    fn into_offer(self) -> Result<InstantServiceOffer, DomainError> {
        Ok(InstantServiceOffer {
            id: InstantServiceOfferId::from_uuid(self.id),
            conversation_id: ConversationId::from_uuid(self.conversation_id),
            store_id: StoreId::from_uuid(self.store_id),
            created_by_user_id: UserId::from_uuid(self.created_by_user_id),
            service_name: self.service_name,
            description: self.description,
            price: Price::new(Money::new(self.price_amount, Currency::Ngn)?)?,
            status: parse_status(&self.status)?,
            responded_at: self.responded_at,
            response_note: self.response_note,
            expires_at: self.expires_at,
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

/// Postgres-backed [`InstantServiceOfferRepository`].
pub struct PgInstantServiceOfferRepository {
    pool: PgPool,
}

impl PgInstantServiceOfferRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl InstantServiceOfferRepository for PgInstantServiceOfferRepository {
    async fn create(&self, offer: &InstantServiceOffer) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO instant_service_offers (
                id, conversation_id, store_id, created_by_user_id, service_name, description,
                price_amount, status, expires_at, created_at, updated_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
            "#,
            offer.id.as_uuid(),
            offer.conversation_id.as_uuid(),
            offer.store_id.as_uuid(),
            offer.created_by_user_id.as_uuid(),
            offer.service_name,
            offer.description,
            offer.price.money().amount(),
            offer.status.as_str(),
            offer.expires_at,
            offer.created_at,
            offer.updated_at,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn find_for_participant(
        &self,
        id: InstantServiceOfferId,
        user_id: UserId,
    ) -> Result<Option<InstantServiceOffer>, DomainError> {
        let row = sqlx::query_as!(
            Row,
            r#"
            SELECT o.id, o.conversation_id, o.store_id, o.created_by_user_id, o.service_name,
                o.description, o.price_amount, o.status, o.responded_at, o.response_note,
                o.expires_at, o.created_at, o.updated_at
            FROM instant_service_offers o
            JOIN conversation_participants cp
                ON cp.conversation_id = o.conversation_id AND cp.user_id = $2
            WHERE o.id = $1
            "#,
            id.as_uuid(),
            user_id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        row.map(Row::into_offer).transpose()
    }

    async fn save(&self, offer: &InstantServiceOffer) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            UPDATE instant_service_offers
            SET status = $2, responded_at = $3, response_note = $4, updated_at = $5
            WHERE id = $1
            "#,
            offer.id.as_uuid(),
            offer.status.as_str(),
            offer.responded_at,
            offer.response_note,
            offer.updated_at,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kudicall_domain::messaging::InstantServiceOffer as Offer;
    use rust_decimal::dec;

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

    async fn seed_store(pool: &PgPool, id: StoreId, owner_id: UserId) {
        sqlx::query!(
            "INSERT INTO stores (id, owner_user_id, name, store_type) VALUES ($1, $2, 'Test store', 'services')",
            id.as_uuid(),
            owner_id.as_uuid(),
        )
        .execute(pool)
        .await
        .unwrap();
    }

    async fn seed_conversation(
        pool: &PgPool,
        id: ConversationId,
        creator_id: UserId,
        participants: &[UserId],
    ) {
        sqlx::query!(
            "INSERT INTO conversations (id, kind, creator_id) VALUES ($1, 'direct', $2)",
            id.as_uuid(),
            creator_id.as_uuid(),
        )
        .execute(pool)
        .await
        .unwrap();
        for p in participants {
            sqlx::query!(
                "INSERT INTO conversation_participants (conversation_id, user_id) VALUES ($1, $2)",
                id.as_uuid(),
                p.as_uuid(),
            )
            .execute(pool)
            .await
            .unwrap();
        }
    }

    fn new_offer(conversation_id: ConversationId, store_id: StoreId, sender: UserId) -> Offer {
        Offer::new(
            InstantServiceOfferId::generate(),
            conversation_id,
            store_id,
            sender,
            "Hair styling".to_string(),
            None,
            Price::new(Money::new(dec!(3500.00), Currency::Ngn).unwrap()).unwrap(),
            Utc::now() + chrono::Duration::hours(24),
            Utc::now(),
        )
        .unwrap()
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn create_then_find_for_participant_round_trips(pool: PgPool) {
        let sender = UserId::generate();
        let recipient = UserId::generate();
        let store_id = StoreId::generate();
        let conversation_id = ConversationId::generate();
        seed_user(&pool, sender).await;
        seed_user(&pool, recipient).await;
        seed_store(&pool, store_id, sender).await;
        seed_conversation(&pool, conversation_id, sender, &[sender, recipient]).await;

        let repo = PgInstantServiceOfferRepository::new(pool);
        let offer = new_offer(conversation_id, store_id, sender);
        repo.create(&offer).await.unwrap();

        let found = repo
            .find_for_participant(offer.id, recipient)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.service_name, "Hair styling");
        assert_eq!(found.status, OfferStatus::Pending);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_for_participant_excludes_a_stranger(pool: PgPool) {
        let sender = UserId::generate();
        let stranger = UserId::generate();
        let store_id = StoreId::generate();
        let conversation_id = ConversationId::generate();
        seed_user(&pool, sender).await;
        seed_user(&pool, stranger).await;
        seed_store(&pool, store_id, sender).await;
        seed_conversation(&pool, conversation_id, sender, &[sender]).await;

        let repo = PgInstantServiceOfferRepository::new(pool);
        let offer = new_offer(conversation_id, store_id, sender);
        repo.create(&offer).await.unwrap();

        assert!(repo
            .find_for_participant(offer.id, stranger)
            .await
            .unwrap()
            .is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn save_persists_a_response(pool: PgPool) {
        let sender = UserId::generate();
        let recipient = UserId::generate();
        let store_id = StoreId::generate();
        let conversation_id = ConversationId::generate();
        seed_user(&pool, sender).await;
        seed_user(&pool, recipient).await;
        seed_store(&pool, store_id, sender).await;
        seed_conversation(&pool, conversation_id, sender, &[sender, recipient]).await;

        let repo = PgInstantServiceOfferRepository::new(pool);
        let mut offer = new_offer(conversation_id, store_id, sender);
        repo.create(&offer).await.unwrap();

        offer
            .respond(false, Some("not today".to_string()), Utc::now())
            .unwrap();
        repo.save(&offer).await.unwrap();

        let found = repo
            .find_for_participant(offer.id, recipient)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.status, OfferStatus::Declined);
        assert_eq!(found.response_note.as_deref(), Some("not today"));
    }
}

//! `PgInstantProductOfferRepository`: the Postgres adapter for instant
//! product offers.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{
    ConversationId, Currency, InstantProductOfferId, Money, OrderId, ProductId, StoreId, UserId,
};
use kudicall_domain::commerce::Price;
use kudicall_domain::error::DomainError;
use kudicall_domain::messaging::value_object::OfferStatus;
use kudicall_domain::messaging::{InstantProductOffer, InstantProductOfferRepository};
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
    product_name: String,
    description: Option<String>,
    price_amount: Decimal,
    status: String,
    responded_at: Option<DateTime<Utc>>,
    response_note: Option<String>,
    saved_product_id: Option<uuid::Uuid>,
    order_id: Option<uuid::Uuid>,
    conversion_value: Option<Decimal>,
    converted_at: Option<DateTime<Utc>>,
    expires_at: DateTime<Utc>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl Row {
    fn into_offer(self) -> Result<InstantProductOffer, DomainError> {
        Ok(InstantProductOffer {
            id: InstantProductOfferId::from_uuid(self.id),
            conversation_id: ConversationId::from_uuid(self.conversation_id),
            store_id: StoreId::from_uuid(self.store_id),
            created_by_user_id: UserId::from_uuid(self.created_by_user_id),
            product_name: self.product_name,
            description: self.description,
            price: Price::new(Money::new(self.price_amount, Currency::Ngn)?)?,
            status: parse_status(&self.status)?,
            responded_at: self.responded_at,
            response_note: self.response_note,
            saved_product_id: self.saved_product_id.map(ProductId::from_uuid),
            order_id: self.order_id.map(OrderId::from_uuid),
            conversion_value: self
                .conversion_value
                .map(|amount| Money::new(amount, Currency::Ngn))
                .transpose()?,
            converted_at: self.converted_at,
            expires_at: self.expires_at,
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

/// Postgres-backed [`InstantProductOfferRepository`].
pub struct PgInstantProductOfferRepository {
    pool: PgPool,
}

impl PgInstantProductOfferRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl InstantProductOfferRepository for PgInstantProductOfferRepository {
    async fn create(&self, offer: &InstantProductOffer) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO instant_product_offers (
                id, conversation_id, store_id, created_by_user_id, product_name, description,
                price_amount, status, expires_at, created_at, updated_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
            "#,
            offer.id.as_uuid(),
            offer.conversation_id.as_uuid(),
            offer.store_id.as_uuid(),
            offer.created_by_user_id.as_uuid(),
            offer.product_name,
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

    async fn find_by_id(
        &self,
        id: InstantProductOfferId,
    ) -> Result<Option<InstantProductOffer>, DomainError> {
        let row = sqlx::query_as!(
            Row,
            r#"
            SELECT id, conversation_id, store_id, created_by_user_id, product_name, description,
                price_amount, status, responded_at, response_note, saved_product_id, order_id,
                conversion_value, converted_at, expires_at, created_at, updated_at
            FROM instant_product_offers
            WHERE id = $1
            "#,
            id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        row.map(Row::into_offer).transpose()
    }

    async fn find_for_participant(
        &self,
        id: InstantProductOfferId,
        user_id: UserId,
    ) -> Result<Option<InstantProductOffer>, DomainError> {
        let row = sqlx::query_as!(
            Row,
            r#"
            SELECT o.id, o.conversation_id, o.store_id, o.created_by_user_id, o.product_name,
                o.description, o.price_amount, o.status, o.responded_at, o.response_note,
                o.saved_product_id, o.order_id, o.conversion_value, o.converted_at, o.expires_at,
                o.created_at, o.updated_at
            FROM instant_product_offers o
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

    async fn save(&self, offer: &InstantProductOffer) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            UPDATE instant_product_offers
            SET status = $2, responded_at = $3, response_note = $4, saved_product_id = $5,
                order_id = $6, conversion_value = $7, converted_at = $8, updated_at = $9
            WHERE id = $1
            "#,
            offer.id.as_uuid(),
            offer.status.as_str(),
            offer.responded_at,
            offer.response_note,
            offer.saved_product_id.map(|id| id.as_uuid()),
            offer.order_id.map(|id| id.as_uuid()),
            offer.conversion_value.map(|m| m.amount()),
            offer.converted_at,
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
    use crate::postgres::wallet::PgWalletRepository;
    use kudicall_domain::messaging::InstantProductOffer as Offer;
    use kudicall_domain::wallet::entity::{LedgerAccount, Wallet};
    use kudicall_domain::wallet::port::WalletRepository;
    use rust_decimal::dec;

    const ESCROW_ACCOUNT_ID: &str = "00000000-0000-4000-8000-000000000001";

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
            "INSERT INTO stores (id, owner_user_id, name, store_type) VALUES ($1, $2, 'Test store', 'goods')",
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

    /// A minimal real order + its balanced ledger transaction, so
    /// `instant_product_offers.order_id`'s foreign key has a row to point
    /// at. Mirrors `postgres::commerce::order_repository::tests::seed_order`.
    async fn seed_order(pool: &PgPool, buyer: UserId, store: StoreId) -> OrderId {
        let account = LedgerAccount::user_wallet(
            kudicall_common::LedgerAccountId::generate(),
            buyer,
            Currency::Ngn,
        );
        let wallet = Wallet::open(kudicall_common::WalletId::generate(), buyer, &account).unwrap();
        PgWalletRepository::new(pool.clone())
            .create(&wallet, &account)
            .await
            .unwrap();

        let escrow: uuid::Uuid = ESCROW_ACCOUNT_ID.parse().unwrap();
        let tx_id = uuid::Uuid::new_v4();
        let mut tx = pool.begin().await.unwrap();
        sqlx::query!(
            r#"
            INSERT INTO ledger_transactions
                (id, kind, status, currency, initiated_via, description, created_at, posted_at)
            VALUES ($1, 'purchase'::ledger_tx_kind, 'posted'::ledger_tx_status, 'NGN',
                    'api'::initiated_via, 'test fixture', now(), now())
            "#,
            tx_id,
        )
        .execute(&mut *tx)
        .await
        .unwrap();
        for (acct, direction, amount) in [
            (account.id().as_uuid(), "debit", dec!(2500.00)),
            (escrow, "credit", dec!(2500.00)),
        ] {
            sqlx::query(
                "INSERT INTO ledger_entries (id, transaction_id, account_id, direction, amount, created_at) \
                 VALUES ($1, $2, $3, $4::entry_direction, $5, now())",
            )
            .bind(uuid::Uuid::new_v4())
            .bind(tx_id)
            .bind(acct)
            .bind(direction)
            .bind(amount)
            .execute(&mut *tx)
            .await
            .unwrap();
        }
        tx.commit().await.unwrap();

        let order_id = OrderId::generate();
        sqlx::query!(
            r#"
            INSERT INTO orders
                (id, buyer_user_id, store_id, status, fee_amount, ledger_transaction_id,
                 created_at, updated_at)
            VALUES ($1, $2, $3, 'placed', 50.0000, $4, now(), now())
            "#,
            order_id.as_uuid(),
            buyer.as_uuid(),
            store.as_uuid(),
            tx_id,
        )
        .execute(pool)
        .await
        .unwrap();
        order_id
    }

    fn new_offer(conversation_id: ConversationId, store_id: StoreId, sender: UserId) -> Offer {
        Offer::new(
            InstantProductOfferId::generate(),
            conversation_id,
            store_id,
            sender,
            "Ankara fabric".to_string(),
            Some("6 yards".to_string()),
            Price::new(Money::new(dec!(2500.00), Currency::Ngn).unwrap()).unwrap(),
            Utc::now() + chrono::Duration::hours(24),
            Utc::now(),
        )
        .unwrap()
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn create_then_find_by_id_round_trips(pool: PgPool) {
        let sender = UserId::generate();
        let recipient = UserId::generate();
        let store_id = StoreId::generate();
        let conversation_id = ConversationId::generate();
        seed_user(&pool, sender).await;
        seed_user(&pool, recipient).await;
        seed_store(&pool, store_id, sender).await;
        seed_conversation(&pool, conversation_id, sender, &[sender, recipient]).await;

        let repo = PgInstantProductOfferRepository::new(pool);
        let offer = new_offer(conversation_id, store_id, sender);
        repo.create(&offer).await.unwrap();

        let found = repo.find_by_id(offer.id).await.unwrap().unwrap();
        assert_eq!(found.id, offer.id);
        assert_eq!(found.product_name, "Ankara fabric");
        assert_eq!(found.price.money().amount(), dec!(2500.00));
        assert_eq!(found.status, OfferStatus::Pending);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_for_participant_scopes_by_conversation_membership(pool: PgPool) {
        let sender = UserId::generate();
        let recipient = UserId::generate();
        let stranger = UserId::generate();
        let store_id = StoreId::generate();
        let conversation_id = ConversationId::generate();
        seed_user(&pool, sender).await;
        seed_user(&pool, recipient).await;
        seed_user(&pool, stranger).await;
        seed_store(&pool, store_id, sender).await;
        seed_conversation(&pool, conversation_id, sender, &[sender, recipient]).await;

        let repo = PgInstantProductOfferRepository::new(pool);
        let offer = new_offer(conversation_id, store_id, sender);
        repo.create(&offer).await.unwrap();

        assert!(repo
            .find_for_participant(offer.id, recipient)
            .await
            .unwrap()
            .is_some());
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

        let repo = PgInstantProductOfferRepository::new(pool);
        let mut offer = new_offer(conversation_id, store_id, sender);
        repo.create(&offer).await.unwrap();

        offer
            .respond(true, Some("great".to_string()), Utc::now())
            .unwrap();
        repo.save(&offer).await.unwrap();

        let found = repo.find_by_id(offer.id).await.unwrap().unwrap();
        assert_eq!(found.status, OfferStatus::Accepted);
        assert_eq!(found.response_note.as_deref(), Some("great"));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn save_persists_a_conversion(pool: PgPool) {
        let sender = UserId::generate();
        let recipient = UserId::generate();
        let store_id = StoreId::generate();
        let conversation_id = ConversationId::generate();
        seed_user(&pool, sender).await;
        seed_user(&pool, recipient).await;
        seed_store(&pool, store_id, sender).await;
        seed_conversation(&pool, conversation_id, sender, &[sender, recipient]).await;

        let repo = PgInstantProductOfferRepository::new(pool.clone());
        let mut offer = new_offer(conversation_id, store_id, sender);
        repo.create(&offer).await.unwrap();
        offer.respond(true, None, Utc::now()).unwrap();
        repo.save(&offer).await.unwrap();

        let order_id = seed_order(&pool, sender, store_id).await;
        let value = Money::new(dec!(2500.00), Currency::Ngn).unwrap();
        offer.mark_converted(order_id, value, Utc::now()).unwrap();
        repo.save(&offer).await.unwrap();

        let found = repo.find_by_id(offer.id).await.unwrap().unwrap();
        assert_eq!(found.order_id, Some(order_id));
        assert_eq!(found.conversion_value, Some(value));
    }
}

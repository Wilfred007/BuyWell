//! Authorized store-scoped projections; authorization and data share a snapshot.

use crate::postgres::map_sqlx;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{Currency, Money, ProductId, ServiceId, ServiceQuoteId, StoreId, UserId};
use kudicall_domain::{
    commerce::{Price, ServiceQuote, VendorCartLine, VendorCartRepository, VendorCartView},
    error::DomainError,
};
use sqlx::{PgPool, Postgres, Transaction};

/// PostgreSQL projection of selections visible to a store's owner or manager.
pub struct PgVendorCartRepository {
    pool: PgPool,
}
impl PgVendorCartRepository {
    /// Wrap the application pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

// Bulk queue JSON identifies candidate recipients, but does not persist the
// accepting recipient. It cannot prove a current team member accepted: fail closed.
// Routed acceptance has both a stable winning attempt and accepting user.
const RELATIONSHIP: &str = r#"
SELECT EXISTS (
    SELECT 1 FROM stores s WHERE s.id = $1 AND s.status = 'active' AND (
        EXISTS (
            SELECT 1 FROM conversations c
            JOIN conversation_participants customer ON customer.conversation_id = c.id AND customer.user_id = $2
            JOIN conversation_participants vendor ON vendor.conversation_id = c.id AND vendor.user_id <> $2
            JOIN store_team_members member ON member.store_id = s.id AND member.user_id = vendor.user_id
            WHERE c.kind = 'direct' AND (
                c.store_id = s.id OR EXISTS (
                    SELECT 1 FROM messages message
                    JOIN product_card_messages card ON card.message_id = message.id
                    WHERE message.conversation_id = c.id AND message.sender_id = $2
                      AND message.deleted_at IS NULL AND message.message_kind = 'cart_product'
                      AND card.store_id = s.id AND card.kind = 'cart_product'
                )
            )
              AND (SELECT count(*) FROM conversation_participants p WHERE p.conversation_id = c.id) = 2
        ) OR EXISTS (
            SELECT 1 FROM call_sessions call
            JOIN store_team_members member ON member.store_id = s.id AND member.user_id = call.callee_user_id
            WHERE call.store_id = s.id AND call.caller_id = $2 AND call.callee_user_id <> $2
              AND call.dispatch_kind = 'store_fanout' AND call.status = 'accepted'
              AND call.accepted_at IS NOT NULL AND call.ended_at IS NULL
        ) OR EXISTS (
            SELECT 1 FROM call_routing_sessions routing
            JOIN call_vendor_queue attempt ON attempt.id = routing.accepted_attempt_id AND attempt.routing_session_id = routing.id
            JOIN call_sessions call ON call.channel_id = routing.channel_id AND call.caller_id = routing.customer_id
            JOIN store_team_members member ON member.store_id = s.id AND member.user_id = attempt.accepted_by_user_id
            WHERE routing.customer_id = $2 AND routing.status = 'CONNECTED'
              AND attempt.store_id = s.id AND attempt.status = 'ACCEPTED' AND attempt.accepted_by_user_id <> $2
              AND call.dispatch_kind = 'routed' AND call.status = 'accepted'
              AND call.accepted_at IS NOT NULL AND call.ended_at IS NULL
        )
    )
)
"#;

async fn relationship(
    tx: &mut Transaction<'_, Postgres>,
    store: StoreId,
    customer: UserId,
) -> Result<bool, DomainError> {
    sqlx::query_scalar::<_, bool>(RELATIONSHIP)
        .bind(store.as_uuid())
        .bind(customer.as_uuid())
        .fetch_one(&mut **tx)
        .await
        .map_err(map_sqlx)
}

#[async_trait]
impl VendorCartRepository for PgVendorCartRepository {
    async fn read(
        &self,
        actor: UserId,
        store: StoreId,
        customer: UserId,
        now: DateTime<Utc>,
    ) -> Result<VendorCartView, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;
        let authorized = sqlx::query_scalar::<_, bool>("SELECT EXISTS (SELECT 1 FROM store_team_members WHERE store_id = $1 AND user_id = $2 AND role IN ('owner', 'manager'))")
            .bind(store.as_uuid()).bind(actor.as_uuid()).fetch_one(&mut *tx).await.map_err(map_sqlx)?;
        if actor == customer || !authorized || !relationship(&mut tx, store, customer).await? {
            return Err(DomainError::NotAuthorizedForStore);
        }
        let rows = sqlx::query!(
            r#"
            SELECT p.id, p.name, p.price_amount, i.quantity
            FROM carts c JOIN cart_items i ON i.cart_id = c.id
            JOIN products p ON p.id = i.product_id
            WHERE c.buyer_user_id = $1 AND p.store_id = $2 AND p.is_active
            ORDER BY p.id
        "#,
            customer.as_uuid(),
            store.as_uuid()
        )
        .fetch_all(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        let products = rows
            .into_iter()
            .map(|row| {
                Ok(VendorCartLine {
                    product_id: ProductId::from_uuid(row.id),
                    product_name: row.name,
                    unit_price: Price::new(Money::new(row.price_amount, Currency::Ngn)?)?,
                    quantity: u32::try_from(row.quantity)
                        .map_err(|_| DomainError::Storage("invalid stored cart quantity".into()))?,
                })
            })
            .collect::<Result<Vec<_>, DomainError>>()?;
        let rows = sqlx::query!(
            r#"
            SELECT q.id, q.service_id, q.store_id, q.vendor_user_id, q.customer_user_id,
                   q.quoted_price, q.expires_at, q.created_at, q.updated_at
            FROM service_quotes q JOIN services s ON s.id = q.service_id AND s.store_id = q.store_id
            WHERE q.customer_user_id = $1 AND q.store_id = $2 AND s.is_active AND q.expires_at > $3
            ORDER BY q.updated_at DESC, q.id
        "#,
            customer.as_uuid(),
            store.as_uuid(),
            now
        )
        .fetch_all(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        let quotes = rows
            .into_iter()
            .map(|row| {
                Ok(ServiceQuote {
                    id: ServiceQuoteId::from_uuid(row.id),
                    service_id: ServiceId::from_uuid(row.service_id),
                    store_id: StoreId::from_uuid(row.store_id),
                    vendor_user_id: UserId::from_uuid(row.vendor_user_id),
                    customer_user_id: UserId::from_uuid(row.customer_user_id),
                    quoted_price: Price::new(Money::new(row.quoted_price, Currency::Ngn)?)?,
                    expires_at: row.expires_at,
                    created_at: row.created_at,
                    updated_at: row.updated_at,
                })
            })
            .collect::<Result<Vec<_>, DomainError>>()?;
        tx.commit().await.map_err(map_sqlx)?;
        Ok(VendorCartView { products, quotes })
    }
    async fn audience(&self, store: StoreId, customer: UserId) -> Result<Vec<UserId>, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;
        sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;
        if !relationship(&mut tx, store, customer).await? {
            tx.commit().await.map_err(map_sqlx)?;
            return Ok(Vec::new());
        }
        let rows = sqlx::query_scalar::<_, uuid::Uuid>("SELECT DISTINCT user_id FROM store_team_members WHERE store_id = $1 AND role IN ('owner', 'manager') AND user_id <> $2 ORDER BY user_id")
            .bind(store.as_uuid()).bind(customer.as_uuid()).fetch_all(&mut *tx).await.map_err(map_sqlx)?;
        tx.commit().await.map_err(map_sqlx)?;
        Ok(rows.into_iter().map(UserId::from_uuid).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use kudicall_common::{CartId, CatalogCategoryId};
    use rust_decimal::dec;

    struct Fixture {
        owner: UserId,
        customer: UserId,
        manager: UserId,
        outsider: UserId,
        store: StoreId,
        other_store: StoreId,
        product: ProductId,
        service: ServiceId,
        now: DateTime<Utc>,
    }

    async fn seed(pool: &PgPool) -> Fixture {
        let f = Fixture {
            owner: UserId::generate(),
            customer: UserId::generate(),
            manager: UserId::generate(),
            outsider: UserId::generate(),
            store: StoreId::generate(),
            other_store: StoreId::generate(),
            product: ProductId::generate(),
            service: ServiceId::generate(),
            now: Utc.timestamp_opt(1_800_000_000, 0).unwrap(),
        };
        for user in [f.owner, f.customer, f.manager, f.outsider] {
            sqlx::query("INSERT INTO users (id, phone_number) VALUES ($1,$2)")
                .bind(user.as_uuid())
                .bind(format!("+234{}", &user.to_string()[..10]))
                .execute(pool)
                .await
                .unwrap();
        }
        for store in [f.store, f.other_store] {
            sqlx::query("INSERT INTO stores (id,owner_user_id,name,store_type,status) VALUES ($1,$2,'Store','product','active')").bind(store.as_uuid()).bind(f.owner.as_uuid()).execute(pool).await.unwrap();
        }
        for (user, role) in [(f.owner, "owner"), (f.manager, "manager")] {
            sqlx::query("INSERT INTO store_team_members (store_id,user_id,role) VALUES ($1,$2,$3)")
                .bind(f.store.as_uuid())
                .bind(user.as_uuid())
                .bind(role)
                .execute(pool)
                .await
                .unwrap();
        }
        let cart = CartId::generate();
        sqlx::query("INSERT INTO carts (id,buyer_user_id) VALUES ($1,$2)")
            .bind(cart.as_uuid())
            .bind(f.customer.as_uuid())
            .execute(pool)
            .await
            .unwrap();
        for (product, store, active) in [
            (f.product, f.store, true),
            (ProductId::generate(), f.other_store, true),
            (ProductId::generate(), f.store, false),
        ] {
            sqlx::query!("INSERT INTO products (id,store_id,name,price_amount,is_active) VALUES ($1,$2,'Widget',123456789.1234,$3)",product.as_uuid(),store.as_uuid(),active).execute(pool).await.unwrap();
            sqlx::query("INSERT INTO cart_items (cart_id,product_id,quantity) VALUES ($1,$2,7)")
                .bind(cart.as_uuid())
                .bind(product.as_uuid())
                .execute(pool)
                .await
                .unwrap();
        }
        let category = CatalogCategoryId::generate();
        sqlx::query("INSERT INTO catalog_categories (id,name) VALUES ($1,'Category')")
            .bind(category.as_uuid())
            .execute(pool)
            .await
            .unwrap();
        for (service, store, active, expires) in [
            (f.service, f.store, true, f.now + chrono::Duration::hours(1)),
            (ServiceId::generate(), f.store, true, f.now),
            (
                ServiceId::generate(),
                f.other_store,
                true,
                f.now + chrono::Duration::hours(1),
            ),
            (
                ServiceId::generate(),
                f.store,
                false,
                f.now + chrono::Duration::hours(1),
            ),
        ] {
            sqlx::query!("INSERT INTO services (id,store_id,category_id,name,price_amount,is_active) VALUES ($1,$2,$3,'Service',100.1234,$4)",service.as_uuid(),store.as_uuid(),category.as_uuid(),active).execute(pool).await.unwrap();
            sqlx::query!("INSERT INTO service_quotes (id,service_id,store_id,vendor_user_id,customer_user_id,quoted_price,expires_at) VALUES ($1,$2,$3,$4,$5,999.8765,$6)",ServiceQuoteId::generate().as_uuid(),service.as_uuid(),store.as_uuid(),f.owner.as_uuid(),f.customer.as_uuid(),expires).execute(pool).await.unwrap();
        }
        f
    }

    async fn conversation(pool: &PgPool, f: &Fixture) -> uuid::Uuid {
        let id = uuid::Uuid::new_v4();
        sqlx::query(
            "INSERT INTO conversations (id,kind,creator_id,store_id) VALUES ($1,'direct',$2,$3)",
        )
        .bind(id)
        .bind(f.customer.as_uuid())
        .bind(f.store.as_uuid())
        .execute(pool)
        .await
        .unwrap();
        for user in [f.customer, f.owner] {
            sqlx::query(
                "INSERT INTO conversation_participants (conversation_id,user_id) VALUES ($1,$2)",
            )
            .bind(id)
            .bind(user.as_uuid())
            .execute(pool)
            .await
            .unwrap();
        }
        id
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn requires_current_membership_and_store_relationship(pool: PgPool) {
        let f = seed(&pool).await;
        let repo = PgVendorCartRepository::new(pool.clone());
        // Existing cart items and vendor-created quotes grant no access.
        assert!(matches!(
            repo.read(f.owner, f.store, f.customer, f.now).await,
            Err(DomainError::NotAuthorizedForStore)
        ));
        assert!(repo.audience(f.store, f.customer).await.unwrap().is_empty());
        conversation(&pool, &f).await;
        for actor in [f.outsider, f.customer] {
            assert!(matches!(
                repo.read(actor, f.store, f.customer, f.now).await,
                Err(DomainError::NotAuthorizedForStore)
            ));
        }
        assert!(matches!(
            repo.read(f.owner, f.other_store, f.customer, f.now).await,
            Err(DomainError::NotAuthorizedForStore)
        ));
        assert_eq!(repo.audience(f.store, f.customer).await.unwrap().len(), 2);
        sqlx::query("DELETE FROM store_team_members WHERE store_id=$1 AND user_id=$2")
            .bind(f.store.as_uuid())
            .bind(f.manager.as_uuid())
            .execute(&pool)
            .await
            .unwrap();
        assert!(matches!(
            repo.read(f.manager, f.store, f.customer, f.now).await,
            Err(DomainError::NotAuthorizedForStore)
        ));
        sqlx::query("DELETE FROM store_team_members WHERE store_id=$1 AND user_id=$2")
            .bind(f.store.as_uuid())
            .bind(f.owner.as_uuid())
            .execute(&pool)
            .await
            .unwrap();
        assert!(repo.audience(f.store, f.customer).await.unwrap().is_empty());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn projects_only_active_store_items_with_exact_prices_and_expiry(pool: PgPool) {
        let f = seed(&pool).await;
        conversation(&pool, &f).await;
        let repo = PgVendorCartRepository::new(pool.clone());
        let view = repo
            .read(f.manager, f.store, f.customer, f.now)
            .await
            .unwrap();
        assert_eq!(view.products.len(), 1);
        assert_eq!(view.products[0].product_id, f.product);
        assert_eq!(view.products[0].quantity, 7);
        assert_eq!(
            view.products[0].unit_price.money().amount(),
            dec!(123456789.1234)
        );
        assert_eq!(view.quotes.len(), 1);
        assert_eq!(view.quotes[0].service_id, f.service);
        assert_eq!(view.quotes[0].quoted_price.money().amount(), dec!(999.8765));
        assert!(repo
            .read(
                f.owner,
                f.store,
                f.customer,
                f.now + chrono::Duration::hours(1)
            )
            .await
            .unwrap()
            .quotes
            .is_empty());
        sqlx::query("DELETE FROM cart_items WHERE product_id=$1")
            .bind(f.product.as_uuid())
            .execute(&pool)
            .await
            .unwrap();
        assert!(repo
            .read(f.owner, f.store, f.customer, f.now)
            .await
            .unwrap()
            .products
            .is_empty());
        sqlx::query("UPDATE stores SET status='inactive' WHERE id=$1")
            .bind(f.store.as_uuid())
            .execute(&pool)
            .await
            .unwrap();
        assert!(matches!(
            repo.read(f.owner, f.store, f.customer, f.now).await,
            Err(DomainError::NotAuthorizedForStore)
        ));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn only_accepted_live_store_call_proves_relationship(pool: PgPool) {
        let f = seed(&pool).await;
        let repo = PgVendorCartRepository::new(pool.clone());
        let call = uuid::Uuid::new_v4();
        sqlx::query("INSERT INTO call_sessions (id,caller_id,dispatch_kind,callee_user_id,store_id,call_type,channel_id,status,created_at) VALUES ($1,$2,'store_fanout',$3,$4,'audio',$5,'ringing',$6)").bind(call).bind(f.customer.as_uuid()).bind(f.owner.as_uuid()).bind(f.store.as_uuid()).bind(call.to_string()).bind(f.now).execute(&pool).await.unwrap();
        assert!(matches!(
            repo.read(f.manager, f.store, f.customer, f.now).await,
            Err(DomainError::NotAuthorizedForStore)
        ));
        sqlx::query("UPDATE call_sessions SET status='accepted',accepted_at=$2 WHERE id=$1")
            .bind(call)
            .bind(f.now)
            .execute(&pool)
            .await
            .unwrap();
        assert_eq!(
            repo.read(f.manager, f.store, f.customer, f.now)
                .await
                .unwrap()
                .products
                .len(),
            1
        );
        sqlx::query("UPDATE call_sessions SET status='ended',ended_at=$2,ended_by=$3 WHERE id=$1")
            .bind(call)
            .bind(f.now)
            .bind(f.owner.as_uuid())
            .execute(&pool)
            .await
            .unwrap();
        assert!(matches!(
            repo.read(f.manager, f.store, f.customer, f.now).await,
            Err(DomainError::NotAuthorizedForStore)
        ));
    }
    async fn card(
        pool: &PgPool,
        f: &Fixture,
        conversation: uuid::Uuid,
        sender: UserId,
        kind: &str,
    ) -> uuid::Uuid {
        let id = uuid::Uuid::new_v4();
        let mut tx = pool.begin().await.unwrap();
        sqlx::query("INSERT INTO messages (id,conversation_id,sender_id,body,message_kind) VALUES ($1,$2,$3,'',$4)").bind(id).bind(conversation).bind(sender.as_uuid()).bind(kind).execute(&mut *tx).await.unwrap();
        sqlx::query!("INSERT INTO product_card_messages (message_id,product_id,store_id,kind,product_name,unit_price,currency,quantity,status) VALUES ($1,$2,$3,$4,'Widget',123456789.1234,'NGN',1,'active')",id,f.product.as_uuid(),f.store.as_uuid(),kind).execute(&mut *tx).await.unwrap();
        tx.commit().await.unwrap();
        id
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn ordinary_direct_chat_requires_visible_buyer_cart_card(pool: PgPool) {
        let f = seed(&pool).await;
        let conversation = conversation(&pool, &f).await;
        sqlx::query("UPDATE conversations SET store_id=NULL WHERE id=$1")
            .bind(conversation)
            .execute(&pool)
            .await
            .unwrap();
        let repo = PgVendorCartRepository::new(pool.clone());
        assert!(matches!(
            repo.read(f.owner, f.store, f.customer, f.now).await,
            Err(DomainError::NotAuthorizedForStore)
        ));
        card(&pool, &f, conversation, f.owner, "shared_product").await;
        card(&pool, &f, conversation, f.owner, "cart_product").await;
        assert!(matches!(
            repo.read(f.owner, f.store, f.customer, f.now).await,
            Err(DomainError::NotAuthorizedForStore)
        ));
        let buyer_card = card(&pool, &f, conversation, f.customer, "cart_product").await;
        assert_eq!(
            repo.read(f.manager, f.store, f.customer, f.now)
                .await
                .unwrap()
                .products
                .len(),
            1
        );
        sqlx::query(
            "INSERT INTO conversation_participants (conversation_id,user_id) VALUES ($1,$2)",
        )
        .bind(conversation)
        .bind(f.outsider.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
        assert!(matches!(
            repo.read(f.owner, f.store, f.customer, f.now).await,
            Err(DomainError::NotAuthorizedForStore)
        ));
        sqlx::query(
            "DELETE FROM conversation_participants WHERE conversation_id=$1 AND user_id=$2",
        )
        .bind(conversation)
        .bind(f.outsider.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query!(
            "UPDATE product_card_messages SET status='removed' WHERE message_id=$1",
            buyer_card
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("DELETE FROM cart_items WHERE product_id=$1")
            .bind(f.product.as_uuid())
            .execute(&pool)
            .await
            .unwrap();
        assert!(repo
            .read(f.owner, f.store, f.customer, f.now)
            .await
            .unwrap()
            .products
            .is_empty());
        sqlx::query("UPDATE messages SET deleted_at=$2 WHERE id=$1")
            .bind(buyer_card)
            .bind(f.now)
            .execute(&pool)
            .await
            .unwrap();
        assert!(matches!(
            repo.read(f.owner, f.store, f.customer, f.now).await,
            Err(DomainError::NotAuthorizedForStore)
        ));
        assert!(repo.audience(f.store, f.customer).await.unwrap().is_empty());
    }
    #[sqlx::test(migrations = "../../migrations")]
    async fn routed_winner_requires_live_call_and_current_accepting_member(pool: PgPool) {
        use crate::postgres::calls::PgRoutingSessionRepository;
        use kudicall_common::{RoutingSessionId, VendorQueueAttemptId};
        use kudicall_domain::calls::port::{
            AcceptAttemptWriteOutcome, RoutingSessionRepository, StartDispatchWriteOutcome,
        };
        use kudicall_domain::calls::{
            BulkTarget, CallIntentType, CallType, FrequencyType, Questionnaire, RoutingSession,
            UrgencyLevel, VendorQueueAttempt,
        };

        let f = seed(&pool).await;
        sqlx::query(
            "INSERT INTO store_team_members (store_id,user_id,role) VALUES ($1,$2,'owner')",
        )
        .bind(f.other_store.as_uuid())
        .bind(f.owner.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
        let winner = VendorQueueAttemptId::generate();
        let session = RoutingSession::preview(
            RoutingSessionId::generate(),
            f.customer,
            uuid::Uuid::new_v4(),
            BulkTarget::Category(41),
            CallType::Audio,
            vec![
                VendorQueueAttempt::new(winner, f.store, 0, None, None, None, None, None),
                VendorQueueAttempt::new(
                    VendorQueueAttemptId::generate(),
                    f.other_store,
                    1,
                    None,
                    None,
                    None,
                    None,
                    None,
                ),
            ],
            f.now + chrono::Duration::minutes(5),
            f.now,
        );
        let questionnaire = Questionnaire {
            intent_type: CallIntentType::ReadyToBuy,
            request_description: "Product enquiry".into(),
            urgency_level: UrgencyLevel::VeryUrgent,
            is_one_time: true,
            location_type: None,
            frequency_type: FrequencyType::Once,
            images: Vec::new(),
        };
        let routing = PgRoutingSessionRepository::new(pool.clone());
        routing.create_preview(&session).await.unwrap();
        let channel = format!("vendor-view-{}", session.batch_id);
        assert!(matches!(
            routing
                .start_dispatch(
                    session.batch_id,
                    f.customer,
                    &channel,
                    &questionnaire,
                    f.now,
                    f.now + chrono::Duration::minutes(1)
                )
                .await
                .unwrap(),
            StartDispatchWriteOutcome::Started { .. }
        ));
        let repo = PgVendorCartRepository::new(pool.clone());
        assert!(matches!(
            repo.read(f.manager, f.store, f.customer, f.now).await,
            Err(DomainError::NotAuthorizedForStore)
        ));
        assert!(matches!(
            routing
                .try_accept_attempt(winner, f.owner, f.now)
                .await
                .unwrap(),
            AcceptAttemptWriteOutcome::Accepted { .. }
        ));
        // Routing acceptance alone is insufficient without the live accepted leg.
        assert!(matches!(
            repo.read(f.manager, f.store, f.customer, f.now).await,
            Err(DomainError::NotAuthorizedForStore)
        ));
        let call = uuid::Uuid::new_v4();
        sqlx::query("INSERT INTO call_sessions (id,caller_id,dispatch_kind,call_type,channel_id,status,accepted_at,created_at) VALUES ($1,$2,'routed','audio',$3,'accepted',$4,$4)").bind(call).bind(f.customer.as_uuid()).bind(&channel).bind(f.now).execute(&pool).await.unwrap();
        assert_eq!(
            repo.read(f.manager, f.store, f.customer, f.now)
                .await
                .unwrap()
                .products
                .len(),
            1
        );
        // The same customer's non-winning store never acquires consent.
        assert!(matches!(
            repo.read(f.owner, f.other_store, f.customer, f.now).await,
            Err(DomainError::NotAuthorizedForStore)
        ));
        assert!(repo
            .audience(f.other_store, f.customer)
            .await
            .unwrap()
            .is_empty());
        sqlx::query("DELETE FROM store_team_members WHERE store_id=$1 AND user_id=$2")
            .bind(f.store.as_uuid())
            .bind(f.owner.as_uuid())
            .execute(&pool)
            .await
            .unwrap();
        assert!(matches!(
            repo.read(f.manager, f.store, f.customer, f.now).await,
            Err(DomainError::NotAuthorizedForStore)
        ));
        assert!(repo.audience(f.store, f.customer).await.unwrap().is_empty());
        sqlx::query(
            "INSERT INTO store_team_members (store_id,user_id,role) VALUES ($1,$2,'owner')",
        )
        .bind(f.store.as_uuid())
        .bind(f.owner.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("UPDATE call_sessions SET status='ended',ended_at=$2,ended_by=$3 WHERE id=$1")
            .bind(call)
            .bind(f.now)
            .bind(f.owner.as_uuid())
            .execute(&pool)
            .await
            .unwrap();
        assert!(matches!(
            repo.read(f.manager, f.store, f.customer, f.now).await,
            Err(DomainError::NotAuthorizedForStore)
        ));
    }
}

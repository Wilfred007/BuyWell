//! Atomic canonical catalog/cart snapshots and retained card history.

use crate::postgres::map_sqlx;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{ConversationId, Currency, MessageId, Money, ProductId, StoreId, UserId};
use kudicall_domain::{
    error::DomainError,
    messaging::{
        Message, MessageBody, MessageDetail, MessageKind, ProductCardDetail, ProductCardKind,
        ProductCardRepository, ProductCardStatus,
    },
};
use sqlx::{PgPool, Postgres, Transaction};
use uuid::Uuid;

/// Postgres adapter deriving product card content exclusively from canonical rows.
pub struct PgProductCardRepository {
    pool: PgPool,
}
impl PgProductCardRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

struct CardRow {
    message_id: Uuid,
    product_id: Uuid,
    store_id: Uuid,
    product_name: String,
    description: Option<String>,
    unit_price: rust_decimal::Decimal,
    image_url: Option<String>,
    quantity: i32,
    status: String,
}
fn card_detail(row: CardRow) -> Result<ProductCardDetail, DomainError> {
    Ok(ProductCardDetail {
        product_id: ProductId::from_uuid(row.product_id),
        store_id: StoreId::from_uuid(row.store_id),
        product_name: row.product_name,
        description: row.description,
        unit_price: Money::new(row.unit_price, Currency::Ngn)?,
        image_url: row.image_url,
        quantity: u32::try_from(row.quantity)
            .map_err(|_| DomainError::Storage("invalid card quantity".into()))?,
        status: match row.status.as_str() {
            "active" => ProductCardStatus::Active,
            "removed" => ProductCardStatus::Removed,
            _ => return Err(DomainError::Storage("invalid card status".into())),
        },
    })
}

/// Batch hydration keeps timeline pagination independent of catalog availability.
pub(super) async fn hydrate(
    pool: &PgPool,
    details: &mut [MessageDetail],
) -> Result<(), DomainError> {
    let ids: Vec<Uuid> = details
        .iter()
        .filter(|d| {
            matches!(
                d.message.kind,
                MessageKind::SharedProduct | MessageKind::CartProduct
            )
        })
        .map(|d| d.message.id.as_uuid())
        .collect();
    if ids.is_empty() {
        return Ok(());
    }
    let rows = sqlx::query_as!(CardRow,
        "SELECT message_id, product_id, store_id, product_name, description, unit_price, image_url, quantity, status FROM product_card_messages WHERE message_id = ANY($1)", &ids)
        .fetch_all(pool).await.map_err(map_sqlx)?;
    let mut cards = std::collections::HashMap::new();
    for row in rows {
        cards.insert(row.message_id, card_detail(row)?);
    }
    for detail in details {
        if matches!(
            detail.message.kind,
            MessageKind::SharedProduct | MessageKind::CartProduct
        ) {
            detail.product_card =
                Some(cards.remove(&detail.message.id.as_uuid()).ok_or_else(|| {
                    DomainError::Storage("missing canonical product card".into())
                })?);
        }
    }
    Ok(())
}

// Both operations acquire conversation, participants (UUID order), cart, store,
// team (UUID order), product, and cart line in that order. Sync first locks its
// single envelope; send never locks an existing envelope, so no reverse cycle.
async fn capture(
    tx: &mut Transaction<'_, Postgres>,
    conversation_id: ConversationId,
    actor_id: UserId,
    product_id: ProductId,
    kind: ProductCardKind,
    retained: Option<&ProductCardDetail>,
) -> Result<ProductCardDetail, DomainError> {
    let conversation = sqlx::query!(
        "SELECT kind, store_id FROM conversations WHERE id = $1 FOR UPDATE",
        conversation_id.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await
    .map_err(map_sqlx)?
    .ok_or(DomainError::ConversationNotFound)?;
    let participants = sqlx::query!("SELECT user_id FROM conversation_participants WHERE conversation_id = $1 ORDER BY user_id FOR UPDATE", conversation_id.as_uuid())
        .fetch_all(&mut **tx).await.map_err(map_sqlx)?;
    if !participants.iter().any(|p| p.user_id == actor_id.as_uuid()) {
        return Err(DomainError::ConversationNotFound);
    }
    if conversation.kind != "direct" || participants.len() != 2 {
        return Err(DomainError::InvalidParticipants);
    }
    let cart = if kind == ProductCardKind::CartProduct {
        sqlx::query!(
            "SELECT id FROM carts WHERE buyer_user_id = $1 FOR UPDATE",
            actor_id.as_uuid()
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(map_sqlx)?
        .map(|c| c.id)
    } else {
        None
    };
    let initial_store = sqlx::query_scalar!(
        "SELECT store_id FROM products WHERE id = $1",
        product_id.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await
    .map_err(map_sqlx)?;
    let store_id = initial_store
        .or_else(|| retained.map(|c| c.store_id.as_uuid()))
        .ok_or(DomainError::ProductNotFound)?;
    if retained.is_some_and(|r| r.store_id.as_uuid() != store_id)
        || conversation.store_id.is_some_and(|id| id != store_id)
    {
        return Err(DomainError::NotAuthorizedForStore);
    }
    let store = sqlx::query!(
        "SELECT status FROM stores WHERE id = $1 FOR UPDATE",
        store_id
    )
    .fetch_optional(&mut **tx)
    .await
    .map_err(map_sqlx)?
    .ok_or(DomainError::StoreNotFound)?;
    let team = sqlx::query!(
        "SELECT user_id FROM store_team_members WHERE store_id = $1 ORDER BY user_id FOR UPDATE",
        store_id
    )
    .fetch_all(&mut **tx)
    .await
    .map_err(map_sqlx)?;
    let authorized = match kind {
        ProductCardKind::SharedProduct => team.iter().any(|m| m.user_id == actor_id.as_uuid()),
        ProductCardKind::CartProduct => participants.iter().any(|p| {
            p.user_id != actor_id.as_uuid() && team.iter().any(|m| m.user_id == p.user_id)
        }),
    };
    if !authorized {
        return Err(DomainError::NotAStoreTeamMember);
    }
    // Store-before-product matches commerce mutation and catalog deletion order.
    // The initial identity lookup only chooses a lock; recheck after locking.
    let product = sqlx::query!("SELECT store_id, name, description, price_amount, is_active FROM products WHERE id = $1 FOR UPDATE", product_id.as_uuid())
        .fetch_optional(&mut **tx).await.map_err(map_sqlx)?;
    if product.as_ref().is_some_and(|p| p.store_id != store_id) {
        return Err(DomainError::NotAuthorizedForStore);
    }
    let quantity = if let Some(cart_id) = cart {
        sqlx::query_scalar!(
            "SELECT quantity FROM cart_items WHERE cart_id = $1 AND product_id = $2 FOR UPDATE",
            cart_id,
            product_id.as_uuid()
        )
        .fetch_optional(&mut **tx)
        .await
        .map_err(map_sqlx)?
    } else if kind == ProductCardKind::SharedProduct {
        Some(1)
    } else {
        None
    };
    if quantity.is_none() {
        if let Some(previous) = retained {
            let mut removed = previous.clone();
            removed.status = ProductCardStatus::Removed;
            return Ok(removed);
        }
        return Err(DomainError::CartItemNotFound);
    }
    let product = product.ok_or(DomainError::ProductNotFound)?;
    if !product.is_active {
        return Err(DomainError::ProductInactive);
    }
    if store.status != "active" {
        return Err(DomainError::StoreInactive);
    }
    let image_url = sqlx::query_scalar!(
        "SELECT url FROM product_images WHERE product_id = $1 ORDER BY position LIMIT 1 FOR SHARE",
        product_id.as_uuid()
    )
    .fetch_optional(&mut **tx)
    .await
    .map_err(map_sqlx)?;
    Ok(ProductCardDetail {
        product_id,
        store_id: StoreId::from_uuid(store_id),
        product_name: product.name,
        description: product.description,
        unit_price: kudicall_domain::commerce::Price::new(Money::new(
            product.price_amount,
            Currency::Ngn,
        )?)?
        .money(),
        image_url,
        quantity: u32::try_from(quantity.ok_or(DomainError::CartItemNotFound)?)
            .map_err(|_| DomainError::Storage("invalid canonical cart quantity".into()))?,
        status: ProductCardStatus::Active,
    })
}
fn detail(message: Message, card: ProductCardDetail) -> MessageDetail {
    MessageDetail {
        message,
        product_card: Some(card),
        receipt: None,
        attachment: None,
        media: None,
        payment_request: None,
        money_sent: None,
    }
}

#[async_trait]
impl ProductCardRepository for PgProductCardRepository {
    async fn send(
        &self,
        conversation_id: ConversationId,
        actor_id: UserId,
        product_id: ProductId,
        kind: ProductCardKind,
        now: DateTime<Utc>,
    ) -> Result<MessageDetail, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;
        let card = capture(&mut tx, conversation_id, actor_id, product_id, kind, None).await?;
        let mut message = Message::new(
            MessageId::generate(),
            conversation_id,
            actor_id,
            MessageBody::from_stored(card.product_name.clone()),
            now,
        );
        message.kind = match kind {
            ProductCardKind::SharedProduct => MessageKind::SharedProduct,
            ProductCardKind::CartProduct => MessageKind::CartProduct,
        };
        sqlx::query!("INSERT INTO messages (id, conversation_id, sender_id, message_kind, body, created_at) VALUES ($1,$2,$3,$4,$5,$6)", message.id.as_uuid(), conversation_id.as_uuid(), actor_id.as_uuid(), kind.as_str(), message.body.as_str(), now)
            .execute(&mut *tx).await.map_err(map_sqlx)?;
        let quantity = i32::try_from(card.quantity)
            .map_err(|_| DomainError::Storage("card quantity overflow".into()))?;
        sqlx::query!("INSERT INTO product_card_messages (message_id,product_id,store_id,kind,product_name,description,unit_price,currency,image_url,quantity,status) VALUES ($1,$2,$3,$4,$5,$6,$7,'NGN',$8,$9,'active')",
            message.id.as_uuid(), product_id.as_uuid(), card.store_id.as_uuid(), kind.as_str(), card.product_name, card.description, card.unit_price.amount(), card.image_url, quantity)
            .execute(&mut *tx).await.map_err(map_sqlx)?;
        tx.commit().await.map_err(map_sqlx)?;
        Ok(detail(message, card))
    }
    async fn sync_cart(
        &self,
        message_id: MessageId,
        actor_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<MessageDetail, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;
        let row = sqlx::query!("SELECT conversation_id, sender_id, message_kind, body, created_at, deleted_at FROM messages WHERE id = $1 AND sender_id = $2 FOR UPDATE", message_id.as_uuid(), actor_id.as_uuid())
            .fetch_optional(&mut *tx).await.map_err(map_sqlx)?.ok_or(DomainError::MessageNotFound)?;
        if row.message_kind != "cart_product" {
            return Err(DomainError::InvalidMessageKind);
        }
        if row.deleted_at.is_some() {
            return Err(DomainError::MessageDeleted);
        }
        let previous = sqlx::query_as!(CardRow, "SELECT message_id,product_id,store_id,product_name,description,unit_price,image_url,quantity,status FROM product_card_messages WHERE message_id=$1", message_id.as_uuid())
            .fetch_one(&mut *tx).await.map_err(map_sqlx)?;
        let previous = card_detail(previous)?;
        let conversation_id = ConversationId::from_uuid(row.conversation_id);
        let card = capture(
            &mut tx,
            conversation_id,
            actor_id,
            previous.product_id,
            ProductCardKind::CartProduct,
            Some(&previous),
        )
        .await?;
        sqlx::query!(
            "UPDATE messages SET edited_at=$2 WHERE id=$1",
            message_id.as_uuid(),
            now
        )
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        let quantity = i32::try_from(card.quantity)
            .map_err(|_| DomainError::Storage("card quantity overflow".into()))?;
        sqlx::query!("UPDATE product_card_messages SET product_name=$2,description=$3,unit_price=$4,image_url=$5,quantity=$6,status=$7 WHERE message_id=$1", message_id.as_uuid(), card.product_name, card.description, card.unit_price.amount(), card.image_url, quantity, card.status.as_str())
            .execute(&mut *tx).await.map_err(map_sqlx)?;
        tx.commit().await.map_err(map_sqlx)?;
        let mut message = Message::new(
            message_id,
            conversation_id,
            actor_id,
            MessageBody::from_stored(row.body),
            row.created_at,
        );
        message.kind = MessageKind::CartProduct;
        message.edited_at = Some(now);
        Ok(detail(message, card))
    }
}

#[cfg(test)]
mod tests {
    use super::super::PgMessageRepository;
    use super::*;
    use kudicall_domain::messaging::MessageRepository;

    async fn fixture(pool: &PgPool) -> (ConversationId, UserId, UserId, ProductId, Uuid) {
        let buyer = UserId::generate();
        let merchant = UserId::generate();
        for id in [buyer, merchant] {
            sqlx::query!(
                "INSERT INTO users(id,phone_number) VALUES($1,$2)",
                id.as_uuid(),
                format!("+234{}", &id.to_string()[..10])
            )
            .execute(pool)
            .await
            .unwrap();
        }
        let store = StoreId::generate();
        let product = ProductId::generate();
        let conversation = ConversationId::generate();
        let cart = Uuid::new_v4();
        sqlx::query!(
            "INSERT INTO stores(id,owner_user_id,name,store_type) VALUES($1,$2,'Shop','product')",
            store.as_uuid(),
            merchant.as_uuid()
        )
        .execute(pool)
        .await
        .unwrap();
        sqlx::query!(
            "INSERT INTO store_team_members(store_id,user_id,role) VALUES($1,$2,'owner')",
            store.as_uuid(),
            merchant.as_uuid()
        )
        .execute(pool)
        .await
        .unwrap();
        sqlx::query!("INSERT INTO products(id,store_id,name,description,price_amount) VALUES($1,$2,'Original','Description',123.4567)",product.as_uuid(),store.as_uuid()).execute(pool).await.unwrap();
        sqlx::query!(
            "INSERT INTO conversations(id,kind,creator_id) VALUES($1,'direct',$2)",
            conversation.as_uuid(),
            buyer.as_uuid()
        )
        .execute(pool)
        .await
        .unwrap();
        for id in [buyer, merchant] {
            sqlx::query!(
                "INSERT INTO conversation_participants(conversation_id,user_id) VALUES($1,$2)",
                conversation.as_uuid(),
                id.as_uuid()
            )
            .execute(pool)
            .await
            .unwrap();
        }
        sqlx::query!(
            "INSERT INTO carts(id,buyer_user_id) VALUES($1,$2)",
            cart,
            buyer.as_uuid()
        )
        .execute(pool)
        .await
        .unwrap();
        sqlx::query!(
            "INSERT INTO cart_items(cart_id,product_id,quantity) VALUES($1,$2,3)",
            cart,
            product.as_uuid()
        )
        .execute(pool)
        .await
        .unwrap();
        (conversation, buyer, merchant, product, cart)
    }
    fn now() -> DateTime<Utc> {
        DateTime::from_timestamp(1_700_000_000, 0).unwrap()
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn shared_snapshot_retains_catalog_price_and_hydrates_history(pool: PgPool) {
        let (conversation, buyer, merchant, product, _) = fixture(&pool).await;
        let repo = PgProductCardRepository::new(pool.clone());
        let sent = repo
            .send(
                conversation,
                merchant,
                product,
                ProductCardKind::SharedProduct,
                now(),
            )
            .await
            .unwrap();
        let expected = sent.product_card.clone().unwrap();
        assert_eq!(expected.unit_price.amount().to_string(), "123.4567");
        sqlx::query!(
            "UPDATE products SET name='Changed',price_amount=999.9999,is_active=false WHERE id=$1",
            product.as_uuid()
        )
        .execute(&pool)
        .await
        .unwrap();
        let timeline = PgMessageRepository::new(pool.clone());
        assert_eq!(
            timeline
                .find_visible(sent.message.id, buyer)
                .await
                .unwrap()
                .unwrap()
                .product_card,
            Some(expected.clone())
        );
        assert_eq!(
            timeline
                .list_for_conversation(conversation, None, 10)
                .await
                .unwrap()[0]
                .product_card,
            Some(expected)
        );
        assert_eq!(
            repo.sync_cart(sent.message.id, merchant, now())
                .await
                .unwrap_err(),
            DomainError::InvalidMessageKind
        );
        assert_eq!(
            repo.send(
                conversation,
                merchant,
                product,
                ProductCardKind::SharedProduct,
                now()
            )
            .await
            .unwrap_err(),
            DomainError::ProductInactive
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn card_authority_rejects_other_cart_and_wrong_store_party(pool: PgPool) {
        let (conversation, buyer, merchant, product, _) = fixture(&pool).await;
        let repo = PgProductCardRepository::new(pool.clone());
        assert_eq!(
            repo.send(
                conversation,
                buyer,
                product,
                ProductCardKind::SharedProduct,
                now()
            )
            .await
            .unwrap_err(),
            DomainError::NotAStoreTeamMember
        );
        assert_eq!(
            repo.send(
                conversation,
                merchant,
                product,
                ProductCardKind::CartProduct,
                now()
            )
            .await
            .unwrap_err(),
            DomainError::NotAStoreTeamMember
        );
        assert_eq!(
            repo.send(
                conversation,
                UserId::generate(),
                product,
                ProductCardKind::CartProduct,
                now()
            )
            .await
            .unwrap_err(),
            DomainError::ConversationNotFound
        );
        let other_store = StoreId::generate();
        sqlx::query!(
            "INSERT INTO stores(id,owner_user_id,name,store_type) VALUES($1,$2,'Other','product')",
            other_store.as_uuid(),
            merchant.as_uuid()
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query!(
            "UPDATE conversations SET store_id=$2 WHERE id=$1",
            conversation.as_uuid(),
            other_store.as_uuid()
        )
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            repo.send(
                conversation,
                buyer,
                product,
                ProductCardKind::CartProduct,
                now()
            )
            .await
            .unwrap_err(),
            DomainError::NotAuthorizedForStore
        );
        sqlx::query!(
            "UPDATE conversations SET store_id=NULL,kind='group' WHERE id=$1",
            conversation.as_uuid()
        )
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            repo.send(
                conversation,
                buyer,
                product,
                ProductCardKind::CartProduct,
                now()
            )
            .await
            .unwrap_err(),
            DomainError::InvalidParticipants
        );
        sqlx::query!(
            "UPDATE conversations SET kind='direct' WHERE id=$1",
            conversation.as_uuid()
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query!(
            "DELETE FROM store_team_members WHERE user_id=$1",
            merchant.as_uuid()
        )
        .execute(&pool)
        .await
        .unwrap();
        assert_eq!(
            repo.send(
                conversation,
                buyer,
                product,
                ProductCardKind::CartProduct,
                now()
            )
            .await
            .unwrap_err(),
            DomainError::NotAStoreTeamMember
        );
        let count = sqlx::query_scalar!("SELECT count(*) FROM messages")
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, Some(0));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn cart_sync_retains_revisions_and_removed_quantity(pool: PgPool) {
        let (conversation, buyer, merchant, product, cart) = fixture(&pool).await;
        let repo = PgProductCardRepository::new(pool.clone());
        let sent = repo
            .send(
                conversation,
                buyer,
                product,
                ProductCardKind::CartProduct,
                now(),
            )
            .await
            .unwrap();
        assert_eq!(
            repo.sync_cart(sent.message.id, merchant, now())
                .await
                .unwrap_err(),
            DomainError::MessageNotFound
        );
        sqlx::query!(
            "UPDATE cart_items SET quantity=7 WHERE cart_id=$1 AND product_id=$2",
            cart,
            product.as_uuid()
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query!(
            "UPDATE products SET price_amount=222.1234,name='Refreshed' WHERE id=$1",
            product.as_uuid()
        )
        .execute(&pool)
        .await
        .unwrap();
        let synced = repo
            .sync_cart(sent.message.id, buyer, now())
            .await
            .unwrap()
            .product_card
            .unwrap();
        assert_eq!(synced.quantity, 7);
        assert_eq!(synced.unit_price.amount().to_string(), "222.1234");
        let old = sqlx::query!("SELECT quantity,unit_price,product_name FROM product_card_revisions WHERE message_id=$1",sent.message.id.as_uuid()).fetch_one(&pool).await.unwrap();
        assert_eq!(old.quantity, 3);
        assert_eq!(old.unit_price.to_string(), "123.4567");
        assert_eq!(old.product_name, "Original");
        sqlx::query!("DELETE FROM cart_items WHERE cart_id=$1", cart)
            .execute(&pool)
            .await
            .unwrap();
        let removed = repo
            .sync_cart(sent.message.id, buyer, now())
            .await
            .unwrap()
            .product_card
            .unwrap();
        assert_eq!(removed.quantity, 7);
        assert_eq!(removed.status, ProductCardStatus::Removed);
        assert_eq!(
            repo.send(
                conversation,
                buyer,
                product,
                ProductCardKind::CartProduct,
                now()
            )
            .await
            .unwrap_err(),
            DomainError::CartItemNotFound
        );
        let timeline = PgMessageRepository::new(pool.clone());
        timeline
            .soft_delete(sent.message.id, buyer, now())
            .await
            .unwrap();
        assert_eq!(
            repo.sync_cart(sent.message.id, buyer, now())
                .await
                .unwrap_err(),
            DomainError::MessageDeleted
        );
        assert_eq!(
            timeline
                .find_visible(sent.message.id, buyer)
                .await
                .unwrap()
                .unwrap()
                .product_card,
            Some(removed)
        );
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn database_rejects_cardless_envelope_and_history_mutation(pool: PgPool) {
        let (conversation, _, merchant, product, _) = fixture(&pool).await;
        let error = sqlx::query!("INSERT INTO messages(id,conversation_id,sender_id,body,message_kind) VALUES($1,$2,$3,'Fake','shared_product')",Uuid::new_v4(),conversation.as_uuid(),merchant.as_uuid()).execute(&pool).await.unwrap_err();
        assert_eq!(
            error.as_database_error().and_then(|e| e.code()).as_deref(),
            Some("23514")
        );
        let sent = PgProductCardRepository::new(pool.clone())
            .send(
                conversation,
                merchant,
                product,
                ProductCardKind::SharedProduct,
                now(),
            )
            .await
            .unwrap();
        assert!(sqlx::query!(
            "UPDATE product_card_messages SET product_name='Tampered' WHERE message_id=$1",
            sent.message.id.as_uuid()
        )
        .execute(&pool)
        .await
        .is_err());
        assert!(sqlx::query!(
            "DELETE FROM product_card_messages WHERE message_id=$1",
            sent.message.id.as_uuid()
        )
        .execute(&pool)
        .await
        .is_err());
    }
}

//! PostgreSQL delivery-receipt adapter.

use std::collections::{HashMap, HashSet};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{ConversationId, MessageId, UserId};
use kudicall_domain::messaging::{DeliveryOutcome, NewDelivery, ReceiptRepository};
use kudicall_domain::DomainError;
use sqlx::PgPool;
use uuid::Uuid;

use crate::postgres::map_sqlx;

/// PostgreSQL-backed [`ReceiptRepository`].
pub struct PgReceiptRepository {
    pool: PgPool,
}

impl PgReceiptRepository {
    /// Wraps a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ReceiptRepository for PgReceiptRepository {
    async fn acknowledge_delivery(
        &self,
        conversation_id: ConversationId,
        recipient_id: UserId,
        message_ids: &[MessageId],
        at: DateTime<Utc>,
    ) -> Result<DeliveryOutcome, DomainError> {
        if message_ids.is_empty() {
            return Err(DomainError::ReceiptRejected);
        }
        let ids: Vec<Uuid> = message_ids.iter().map(|id| id.as_uuid()).collect();
        let distinct: HashSet<Uuid> = ids.iter().copied().collect();

        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;

        // The recipient must be a participant of a direct (or store) chat.
        // Groups never get receipts. Both refusals are the same error so a
        // caller cannot tell which condition failed.
        let kind = sqlx::query_scalar!(
            r#"
            SELECT c.kind
            FROM conversations c
            JOIN conversation_participants p
              ON p.conversation_id = c.id AND p.user_id = $2
            WHERE c.id = $1
            "#,
            conversation_id.as_uuid(),
            recipient_id.as_uuid(),
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        if kind.as_deref() != Some("direct") {
            return Err(DomainError::ReceiptRejected);
        }

        let rows = sqlx::query!(
            "SELECT id, sender_id FROM messages WHERE id = ANY($1) AND conversation_id = $2",
            &ids,
            conversation_id.as_uuid(),
        )
        .fetch_all(&mut *tx)
        .await
        .map_err(map_sqlx)?;
        let senders: HashMap<Uuid, Uuid> = rows.iter().map(|r| (r.id, r.sender_id)).collect();
        if senders.len() != distinct.len()
            || senders
                .values()
                .any(|sender| *sender == recipient_id.as_uuid())
        {
            return Err(DomainError::ReceiptRejected);
        }

        let inserted = sqlx::query_scalar!(
            r#"
            INSERT INTO message_receipts (message_id, recipient_id, delivered_at)
            SELECT m, $2, $3 FROM unnest($1::uuid[]) AS m
            ON CONFLICT (message_id, recipient_id) DO NOTHING
            RETURNING message_id
            "#,
            &ids,
            recipient_id.as_uuid(),
            at,
        )
        .fetch_all(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        tx.commit().await.map_err(map_sqlx)?;

        let newly_delivered = inserted
            .into_iter()
            .filter_map(|id| {
                senders.get(&id).map(|sender| NewDelivery {
                    message_id: MessageId::from_uuid(id),
                    sender_id: UserId::from_uuid(*sender),
                })
            })
            .collect();
        Ok(DeliveryOutcome {
            accepted: message_ids.to_vec(),
            newly_delivered,
            delivered_at: at,
        })
    }
}

/// Shared Postgres fixtures for receipt tests (this file and the engagement,
/// message and conversation adapters' receipt tests).
#[cfg(test)]
pub(crate) mod fixture {
    use chrono::{DateTime, Duration, Utc};
    use kudicall_common::{ConversationId, MessageId, UserId};
    use kudicall_domain::messaging::{Message, MessageBody, MessageRepository};
    use sqlx::PgPool;

    use crate::postgres::messaging::PgMessageRepository;

    /// Two users with one direct conversation, plus a second direct
    /// conversation `other_conversation` between `a` and a third user `c`.
    pub struct Fixture {
        pub pool: PgPool,
        pub a: UserId,
        pub b: UserId,
        pub c: UserId,
        pub conversation: ConversationId,
        pub other_conversation: ConversationId,
        pub base: DateTime<Utc>,
    }

    async fn user(pool: &PgPool, phone: &str) -> UserId {
        let id = UserId::generate();
        sqlx::query("INSERT INTO users (id, phone_number) VALUES ($1, $2)")
            .bind(id.as_uuid())
            .bind(phone)
            .execute(pool)
            .await
            .expect("insert user");
        id
    }

    pub async fn conversation(
        pool: &PgPool,
        kind: &str,
        members: &[UserId],
        at: DateTime<Utc>,
    ) -> ConversationId {
        let id = ConversationId::generate();
        let name = (kind == "group").then_some("group chat");
        sqlx::query(
            "INSERT INTO conversations (id, kind, name, creator_id, created_at, updated_at) \
             VALUES ($1, $2, $3, $4, $5, $5)",
        )
        .bind(id.as_uuid())
        .bind(kind)
        .bind(name)
        .bind(members[0].as_uuid())
        .bind(at)
        .execute(pool)
        .await
        .expect("insert conversation");
        for member in members {
            sqlx::query(
                "INSERT INTO conversation_participants (conversation_id, user_id, joined_at) \
                 VALUES ($1, $2, $3)",
            )
            .bind(id.as_uuid())
            .bind(member.as_uuid())
            .bind(at)
            .execute(pool)
            .await
            .expect("insert participant");
        }
        id
    }

    impl Fixture {
        pub async fn new(pool: PgPool) -> Self {
            let a = user(&pool, "+2348012400001").await;
            let b = user(&pool, "+2348012400002").await;
            let c = user(&pool, "+2348012400003").await;
            let base = DateTime::from_timestamp(1_700_000_000, 0).expect("timestamp");
            let conversation = conversation(&pool, "direct", &[a, b], base).await;
            let other_conversation = conversation_for(&pool, a, c, base).await;
            Self {
                pool,
                a,
                b,
                c,
                conversation,
                other_conversation,
                base,
            }
        }

        /// Time `secs` seconds after the fixture epoch.
        pub fn at(&self, secs: i64) -> DateTime<Utc> {
            self.base + Duration::seconds(secs)
        }

        /// Appends a text message and returns its id.
        pub async fn send(
            &self,
            conversation: ConversationId,
            sender: UserId,
            secs: i64,
        ) -> MessageId {
            let message = Message::new(
                MessageId::generate(),
                conversation,
                sender,
                MessageBody::parse("hello").expect("body"),
                self.at(secs),
            );
            PgMessageRepository::new(self.pool.clone())
                .append(&message)
                .await
                .expect("append message");
            message.id
        }

        /// `(delivered_at, read_at)` of `message`'s receipt row, if any.
        pub async fn receipt(
            &self,
            message: MessageId,
        ) -> Option<(DateTime<Utc>, Option<DateTime<Utc>>)> {
            sqlx::query_as::<_, (DateTime<Utc>, Option<DateTime<Utc>>)>(
                "SELECT delivered_at, read_at FROM message_receipts WHERE message_id = $1",
            )
            .bind(message.as_uuid())
            .fetch_optional(&self.pool)
            .await
            .expect("select receipt")
        }

        /// How many receipt rows exist in total.
        pub async fn receipt_count(&self) -> i64 {
            sqlx::query_scalar("SELECT COUNT(*) FROM message_receipts")
                .fetch_one(&self.pool)
                .await
                .expect("count receipts")
        }
    }

    async fn conversation_for(
        pool: &PgPool,
        x: UserId,
        y: UserId,
        at: DateTime<Utc>,
    ) -> ConversationId {
        conversation(pool, "direct", &[x, y], at).await
    }
}

#[cfg(test)]
mod tests {
    use super::fixture::Fixture;
    use super::*;

    #[sqlx::test(migrations = "../../migrations")]
    async fn ack_creates_a_receipt_and_reports_it_as_new(pool: PgPool) {
        let f = Fixture::new(pool.clone()).await;
        let message = f.send(f.conversation, f.a, 1).await;
        let repo = PgReceiptRepository::new(pool);

        let outcome = repo
            .acknowledge_delivery(f.conversation, f.b, &[message], f.at(5))
            .await
            .unwrap();

        assert_eq!(outcome.accepted, vec![message]);
        assert_eq!(outcome.newly_delivered.len(), 1);
        assert_eq!(outcome.newly_delivered[0].message_id, message);
        assert_eq!(outcome.newly_delivered[0].sender_id, f.a);
        assert_eq!(outcome.delivered_at, f.at(5));
        assert_eq!(f.receipt(message).await, Some((f.at(5), None)));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_repeated_ack_keeps_the_first_timestamp_and_reports_nothing_new(pool: PgPool) {
        let f = Fixture::new(pool.clone()).await;
        let message = f.send(f.conversation, f.a, 1).await;
        let repo = PgReceiptRepository::new(pool);
        repo.acknowledge_delivery(f.conversation, f.b, &[message], f.at(5))
            .await
            .unwrap();

        let second = repo
            .acknowledge_delivery(f.conversation, f.b, &[message], f.at(99))
            .await
            .unwrap();

        assert_eq!(second.accepted, vec![message]);
        assert!(second.newly_delivered.is_empty());
        assert_eq!(f.receipt(message).await, Some((f.at(5), None)));
        assert_eq!(f.receipt_count().await, 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn acknowledging_your_own_message_is_rejected_and_writes_nothing(pool: PgPool) {
        let f = Fixture::new(pool.clone()).await;
        let mine = f.send(f.conversation, f.a, 1).await;
        let theirs = f.send(f.conversation, f.b, 2).await;
        let repo = PgReceiptRepository::new(pool);

        // `a` acks a batch containing a message `a` itself sent.
        let result = repo
            .acknowledge_delivery(f.conversation, f.a, &[theirs, mine], f.at(5))
            .await;

        assert_eq!(result, Err(DomainError::ReceiptRejected));
        assert_eq!(f.receipt_count().await, 0);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_batch_with_a_message_from_another_conversation_is_rejected_whole(pool: PgPool) {
        let f = Fixture::new(pool.clone()).await;
        let here = f.send(f.conversation, f.a, 1).await;
        let elsewhere = f.send(f.other_conversation, f.a, 2).await;
        let repo = PgReceiptRepository::new(pool);

        let result = repo
            .acknowledge_delivery(f.conversation, f.b, &[here, elsewhere], f.at(5))
            .await;

        assert_eq!(result, Err(DomainError::ReceiptRejected));
        assert_eq!(f.receipt_count().await, 0);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn an_unknown_message_id_is_rejected(pool: PgPool) {
        let f = Fixture::new(pool.clone()).await;
        let repo = PgReceiptRepository::new(pool);

        let result = repo
            .acknowledge_delivery(f.conversation, f.b, &[MessageId::generate()], f.at(5))
            .await;

        assert_eq!(result, Err(DomainError::ReceiptRejected));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn an_empty_batch_is_rejected(pool: PgPool) {
        let f = Fixture::new(pool.clone()).await;
        let repo = PgReceiptRepository::new(pool);

        let result = repo
            .acknowledge_delivery(f.conversation, f.b, &[], f.at(5))
            .await;

        assert_eq!(result, Err(DomainError::ReceiptRejected));
    }
}

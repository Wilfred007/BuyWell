//! PostgreSQL engagement-state adapter.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{ConversationId, MessageId, UserId};
use kudicall_domain::messaging::{
    ConversationReadState, MessageEngagementRepository, MessageReaction, NewDelivery, Reaction,
    ReadAdvance,
};
use kudicall_domain::DomainError;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// PostgreSQL-backed read cursor and reaction persistence.
pub struct PgMessageEngagementRepository {
    pool: PgPool,
}

impl PgMessageEngagementRepository {
    /// Wraps a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn map_state(
    conversation_id: uuid::Uuid,
    user_id: uuid::Uuid,
    message_id: uuid::Uuid,
    read_at: DateTime<Utc>,
) -> ConversationReadState {
    ConversationReadState {
        conversation_id: ConversationId::from_uuid(conversation_id),
        user_id: UserId::from_uuid(user_id),
        last_read_message_id: MessageId::from_uuid(message_id),
        read_at,
    }
}

#[async_trait]
impl MessageEngagementRepository for PgMessageEngagementRepository {
    async fn advance_read(
        &self,
        conversation_id: ConversationId,
        user_id: UserId,
        through: MessageId,
        at: DateTime<Utc>,
    ) -> Result<ReadAdvance, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;

        // Where the cursor stands before this call, locking its row so two
        // concurrent advances for the same reader serialise. Receipts are
        // written only for messages strictly after this position, so an
        // already-read message never receives a fresh timestamp.
        let previous = sqlx::query!(
            r#"
            SELECT m.created_at AS "created_at!", m.id AS "id!"
            FROM conversation_read_state rs
            JOIN messages m ON m.id = rs.last_read_message_id
            WHERE rs.conversation_id = $1 AND rs.user_id = $2
            FOR UPDATE OF rs
            "#,
            conversation_id.as_uuid(),
            user_id.as_uuid(),
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        let row = sqlx::query!(
            r#"
            WITH target AS (
                SELECT id, created_at
                FROM messages
                WHERE id = $3 AND conversation_id = $1
            )
            INSERT INTO conversation_read_state
                (conversation_id, user_id, last_read_message_id, read_at)
            SELECT $1, $2, target.id, $4 FROM target
            ON CONFLICT (conversation_id, user_id) DO UPDATE
            SET last_read_message_id = EXCLUDED.last_read_message_id,
                read_at = EXCLUDED.read_at
            WHERE EXISTS (
                SELECT 1
                FROM messages current_message, target
                WHERE current_message.id = conversation_read_state.last_read_message_id
                  AND (current_message.created_at, current_message.id)
                      < (target.created_at, target.id)
            )
            RETURNING conversation_id, user_id, last_read_message_id, read_at
            "#,
            conversation_id.as_uuid(),
            user_id.as_uuid(),
            through.as_uuid(),
            at,
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        let Some(row) = row else {
            // The cursor did not move (retry, or an older message): nothing
            // is newly read and no receipt may change.
            tx.commit().await.map_err(map_sqlx)?;
            let state = self
                .read_state(conversation_id, user_id)
                .await?
                .ok_or(DomainError::MessageNotFound)?;
            return Ok(ReadAdvance {
                state,
                newly_read: Vec::new(),
            });
        };

        // Mark incoming messages in (old cursor, through] as read, and
        // establish delivery at the same instant if no ack arrived first.
        // `delivered_at` is never replaced; `read_at` is clamped so the
        // `read_at >= delivered_at` constraint holds even with clock skew
        // between replicas. Group conversations get no receipts.
        let read_ids = sqlx::query_scalar!(
            r#"
            WITH target AS (
                SELECT created_at, id FROM messages WHERE id = $3
            ),
            covered AS (
                SELECT m.id
                FROM messages m
                JOIN conversations c ON c.id = m.conversation_id
                CROSS JOIN target t
                WHERE m.conversation_id = $1
                  AND c.kind = 'direct'
                  AND m.sender_id <> $2
                  AND (m.created_at, m.id) <= (t.created_at, t.id)
                  AND ($5::timestamptz IS NULL
                       OR (m.created_at, m.id) > ($5::timestamptz, $6::uuid))
            )
            INSERT INTO message_receipts (message_id, recipient_id, delivered_at, read_at)
            SELECT id, $2, $4, $4 FROM covered
            ON CONFLICT (message_id, recipient_id) DO UPDATE
            SET read_at = GREATEST(message_receipts.delivered_at, EXCLUDED.read_at)
            WHERE message_receipts.read_at IS NULL
            RETURNING message_id
            "#,
            conversation_id.as_uuid(),
            user_id.as_uuid(),
            through.as_uuid(),
            at,
            previous.as_ref().map(|p| p.created_at),
            previous.as_ref().map(|p| p.id),
        )
        .fetch_all(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        let senders = sqlx::query!(
            "SELECT id, sender_id FROM messages WHERE id = ANY($1)",
            &read_ids,
        )
        .fetch_all(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        tx.commit().await.map_err(map_sqlx)?;

        Ok(ReadAdvance {
            state: map_state(
                row.conversation_id,
                row.user_id,
                row.last_read_message_id,
                row.read_at,
            ),
            newly_read: senders
                .into_iter()
                .map(|r| NewDelivery {
                    message_id: MessageId::from_uuid(r.id),
                    sender_id: UserId::from_uuid(r.sender_id),
                })
                .collect(),
        })
    }

    async fn read_state(
        &self,
        conversation_id: ConversationId,
        user_id: UserId,
    ) -> Result<Option<ConversationReadState>, DomainError> {
        let row = sqlx::query!(
            "SELECT conversation_id, user_id, last_read_message_id, read_at \
             FROM conversation_read_state WHERE conversation_id = $1 AND user_id = $2",
            conversation_id.as_uuid(),
            user_id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(row.map(|row| {
            map_state(
                row.conversation_id,
                row.user_id,
                row.last_read_message_id,
                row.read_at,
            )
        }))
    }

    async fn add_reaction(&self, reaction: &MessageReaction) -> Result<(), DomainError> {
        sqlx::query!(
            "INSERT INTO message_reactions (message_id, user_id, reaction, created_at) \
             VALUES ($1, $2, $3, $4) ON CONFLICT DO NOTHING",
            reaction.message_id.as_uuid(),
            reaction.user_id.as_uuid(),
            reaction.reaction.as_str(),
            reaction.created_at,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn remove_reaction(
        &self,
        message_id: MessageId,
        user_id: UserId,
        reaction: &Reaction,
    ) -> Result<(), DomainError> {
        sqlx::query!(
            "DELETE FROM message_reactions WHERE message_id = $1 AND user_id = $2 AND reaction = $3",
            message_id.as_uuid(),
            user_id.as_uuid(),
            reaction.as_str(),
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn list_reactions(
        &self,
        message_id: MessageId,
    ) -> Result<Vec<MessageReaction>, DomainError> {
        let rows = sqlx::query!(
            "SELECT message_id, user_id, reaction, created_at FROM message_reactions \
             WHERE message_id = $1 ORDER BY created_at, user_id",
            message_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(rows
            .into_iter()
            .map(|row| MessageReaction {
                message_id: MessageId::from_uuid(row.message_id),
                user_id: UserId::from_uuid(row.user_id),
                reaction: Reaction::from_stored(row.reaction),
                created_at: row.created_at,
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use kudicall_domain::messaging::{Conversation, Message, MessageBody, MessageRepository};

    use crate::postgres::messaging::receipt_repository::fixture::{conversation, Fixture};
    use crate::postgres::messaging::PgReceiptRepository;
    use kudicall_domain::messaging::ReceiptRepository;

    #[sqlx::test(migrations = "../../migrations")]
    async fn read_before_delivery_establishes_delivery_and_a_late_ack_changes_nothing(
        pool: PgPool,
    ) {
        let f = Fixture::new(pool.clone()).await;
        let message = f.send(f.conversation, f.a, 1).await;
        let engagement = PgMessageEngagementRepository::new(pool.clone());

        let advance = engagement
            .advance_read(f.conversation, f.b, message, f.at(10))
            .await
            .unwrap();

        assert_eq!(advance.newly_read.len(), 1);
        assert_eq!(advance.newly_read[0].message_id, message);
        assert_eq!(advance.newly_read[0].sender_id, f.a);
        assert_eq!(f.receipt(message).await, Some((f.at(10), Some(f.at(10)))));

        let late = PgReceiptRepository::new(pool)
            .acknowledge_delivery(f.conversation, f.b, &[message], f.at(50))
            .await
            .unwrap();
        assert!(late.newly_delivered.is_empty());
        assert_eq!(f.receipt(message).await, Some((f.at(10), Some(f.at(10)))));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn read_after_delivery_keeps_the_first_delivery_time(pool: PgPool) {
        let f = Fixture::new(pool.clone()).await;
        let message = f.send(f.conversation, f.a, 1).await;
        PgReceiptRepository::new(pool.clone())
            .acknowledge_delivery(f.conversation, f.b, &[message], f.at(5))
            .await
            .unwrap();
        let engagement = PgMessageEngagementRepository::new(pool);

        let advance = engagement
            .advance_read(f.conversation, f.b, message, f.at(10))
            .await
            .unwrap();

        assert_eq!(advance.newly_read.len(), 1);
        assert_eq!(f.receipt(message).await, Some((f.at(5), Some(f.at(10)))));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn only_messages_after_the_old_cursor_get_new_read_times(pool: PgPool) {
        let f = Fixture::new(pool.clone()).await;
        let m1 = f.send(f.conversation, f.a, 1).await;
        let m2 = f.send(f.conversation, f.a, 2).await;
        let m3 = f.send(f.conversation, f.a, 3).await;
        let engagement = PgMessageEngagementRepository::new(pool);
        engagement
            .advance_read(f.conversation, f.b, m1, f.at(10))
            .await
            .unwrap();

        let advance = engagement
            .advance_read(f.conversation, f.b, m3, f.at(20))
            .await
            .unwrap();

        let ids: Vec<_> = advance.newly_read.iter().map(|n| n.message_id).collect();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&m2) && ids.contains(&m3));
        assert_eq!(f.receipt(m1).await, Some((f.at(10), Some(f.at(10)))));
        assert_eq!(f.receipt(m2).await, Some((f.at(20), Some(f.at(20)))));
        assert_eq!(f.receipt(m3).await, Some((f.at(20), Some(f.at(20)))));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn re_advancing_to_the_same_or_an_older_message_writes_nothing(pool: PgPool) {
        let f = Fixture::new(pool.clone()).await;
        let m1 = f.send(f.conversation, f.a, 1).await;
        let m2 = f.send(f.conversation, f.a, 2).await;
        let engagement = PgMessageEngagementRepository::new(pool);
        engagement
            .advance_read(f.conversation, f.b, m2, f.at(10))
            .await
            .unwrap();

        let same = engagement
            .advance_read(f.conversation, f.b, m2, f.at(30))
            .await
            .unwrap();
        let older = engagement
            .advance_read(f.conversation, f.b, m1, f.at(40))
            .await
            .unwrap();

        assert!(same.newly_read.is_empty());
        assert!(older.newly_read.is_empty());
        assert_eq!(f.receipt(m1).await, Some((f.at(10), Some(f.at(10)))));
        assert_eq!(f.receipt(m2).await, Some((f.at(10), Some(f.at(10)))));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_readers_own_messages_never_get_a_receipt(pool: PgPool) {
        let f = Fixture::new(pool.clone()).await;
        let theirs = f.send(f.conversation, f.a, 1).await;
        let mine = f.send(f.conversation, f.b, 2).await;
        let engagement = PgMessageEngagementRepository::new(pool);

        let advance = engagement
            .advance_read(f.conversation, f.b, mine, f.at(10))
            .await
            .unwrap();

        assert_eq!(advance.newly_read.len(), 1);
        assert_eq!(advance.newly_read[0].message_id, theirs);
        assert_eq!(f.receipt(mine).await, None);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn group_conversations_get_no_receipts(pool: PgPool) {
        let f = Fixture::new(pool.clone()).await;
        let group = conversation(&pool, "group", &[f.a, f.b, f.c], f.base).await;
        let message = f.send(group, f.a, 1).await;
        let engagement = PgMessageEngagementRepository::new(pool);

        let advance = engagement
            .advance_read(group, f.b, message, f.at(10))
            .await
            .unwrap();

        assert!(advance.newly_read.is_empty());
        assert_eq!(f.receipt_count().await, 0);
        assert_eq!(advance.state.last_read_message_id, message);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn concurrent_older_advance_never_regresses_cursor(pool: PgPool) {
        let user = UserId::generate();
        let other = UserId::generate();
        for (id, phone) in [(user, "+2348012311101"), (other, "+2348012311102")] {
            sqlx::query("INSERT INTO users (id, phone_number) VALUES ($1, $2)")
                .bind(id.as_uuid())
                .bind(phone)
                .execute(&pool)
                .await
                .unwrap();
        }
        let now = DateTime::from_timestamp(1_700_000_000, 0).unwrap();
        let (conversation, participants) =
            Conversation::create_direct(ConversationId::generate(), user, other, now).unwrap();
        sqlx::query("INSERT INTO conversations (id, kind, creator_id, created_at, updated_at) VALUES ($1, 'direct', $2, $3, $3)")
            .bind(conversation.id.as_uuid()).bind(user.as_uuid()).bind(now)
            .execute(&pool).await.unwrap();
        for participant in participants {
            sqlx::query("INSERT INTO conversation_participants (conversation_id, user_id, joined_at) VALUES ($1, $2, $3)")
                .bind(conversation.id.as_uuid()).bind(participant.user_id.as_uuid()).bind(now)
                .execute(&pool).await.unwrap();
        }
        let messages = crate::postgres::messaging::PgMessageRepository::new(pool.clone());
        let older = Message::new(
            MessageId::generate(),
            conversation.id,
            other,
            MessageBody::parse("older").unwrap(),
            now,
        );
        let newer = Message::new(
            MessageId::generate(),
            conversation.id,
            other,
            MessageBody::parse("newer").unwrap(),
            now + Duration::seconds(1),
        );
        messages.append(&older).await.unwrap();
        messages.append(&newer).await.unwrap();

        let repository = PgMessageEngagementRepository::new(pool);
        let (new_result, old_result) = tokio::join!(
            repository.advance_read(conversation.id, user, newer.id, now),
            repository.advance_read(conversation.id, user, older.id, now),
        );
        new_result.unwrap();
        old_result.unwrap();
        assert_eq!(
            repository
                .read_state(conversation.id, user)
                .await
                .unwrap()
                .unwrap()
                .last_read_message_id,
            newer.id
        );
    }
}

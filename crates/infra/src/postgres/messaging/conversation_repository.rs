//! `PgConversationRepository`: the Postgres adapter for conversations and
//! their participants.

use async_trait::async_trait;
use kudicall_common::{ConversationId, MessageId, StoreId, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::messaging::{
    Conversation, ConversationKind, ConversationLastMessage, ConversationName,
    ConversationParticipant, ConversationPerson, ConversationRepository, ConversationStoreContext,
    ConversationSummary, MessageKind, MessageReceipt, ReceiptStatus, GROUP_PARTICIPANTS_IN_LIST,
};
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Parses a stored `kind` string. An unparseable value is an
/// internal-consistency bug (the column only ever receives
/// `ConversationKind::as_str()`'s output), not user input, so it maps to the
/// opaque `Storage` error rather than a client-facing variant.
fn parse_kind(raw: &str) -> Result<ConversationKind, DomainError> {
    ConversationKind::parse(raw)
        .ok_or_else(|| DomainError::Storage(format!("unknown conversation kind: {raw}")))
}

/// Postgres-backed [`ConversationRepository`].
pub struct PgConversationRepository {
    pool: PgPool,
}

impl PgConversationRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ConversationRepository for PgConversationRepository {
    async fn create(
        &self,
        conversation: &Conversation,
        participants: &[ConversationParticipant],
    ) -> Result<(), DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;
        sqlx::query!(
            "INSERT INTO conversations (id, kind, name, creator_id, store_id, created_at, updated_at) VALUES ($1, $2, $3, $4, $5, $6, $6)",
            conversation.id.as_uuid(),
            conversation.kind.as_str(),
            conversation.name.as_ref().map(ConversationName::as_str),
            conversation.creator_id.as_uuid(),
            conversation.store_id.map(|id| id.as_uuid()),
            conversation.created_at,
        )
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        for p in participants {
            sqlx::query!(
                "INSERT INTO conversation_participants (conversation_id, user_id, joined_at) VALUES ($1, $2, $3)",
                p.conversation_id.as_uuid(),
                p.user_id.as_uuid(),
                p.joined_at,
            )
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;
        }

        tx.commit().await.map_err(map_sqlx)?;
        Ok(())
    }

    async fn find_direct_between(
        &self,
        user_a: UserId,
        user_b: UserId,
    ) -> Result<Option<Conversation>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, kind, name, creator_id, store_id, created_at, updated_at FROM conversations c
            WHERE c.kind = 'direct'
              AND EXISTS (SELECT 1 FROM conversation_participants WHERE conversation_id = c.id AND user_id = $1)
              AND EXISTS (SELECT 1 FROM conversation_participants WHERE conversation_id = c.id AND user_id = $2)
            LIMIT 1
            "#,
            user_a.as_uuid(),
            user_b.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        row.map(|row| {
            Ok(Conversation {
                id: ConversationId::from_uuid(row.id),
                kind: parse_kind(&row.kind)?,
                name: row.name.map(ConversationName::from_stored),
                creator_id: UserId::from_uuid(row.creator_id),
                store_id: row.store_id.map(StoreId::from_uuid),
                created_at: row.created_at,
                updated_at: row.updated_at,
            })
        })
        .transpose()
    }

    async fn find_direct_for_store(
        &self,
        user_a: UserId,
        user_b: UserId,
        store_id: StoreId,
    ) -> Result<Option<Conversation>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, kind, name, creator_id, store_id, created_at, updated_at FROM conversations c
            WHERE c.kind = 'direct'
              AND c.store_id = $3
              AND EXISTS (SELECT 1 FROM conversation_participants WHERE conversation_id = c.id AND user_id = $1)
              AND EXISTS (SELECT 1 FROM conversation_participants WHERE conversation_id = c.id AND user_id = $2)
            ORDER BY c.created_at, c.id
            LIMIT 1
            "#,
            user_a.as_uuid(),
            user_b.as_uuid(),
            store_id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        row.map(|row| {
            Ok(Conversation {
                id: ConversationId::from_uuid(row.id),
                kind: parse_kind(&row.kind)?,
                name: row.name.map(ConversationName::from_stored),
                creator_id: UserId::from_uuid(row.creator_id),
                store_id: row.store_id.map(StoreId::from_uuid),
                created_at: row.created_at,
                updated_at: row.updated_at,
            })
        })
        .transpose()
    }

    async fn find_for_participant(
        &self,
        id: ConversationId,
        actor_id: UserId,
    ) -> Result<Option<Conversation>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, kind, name, creator_id, store_id, created_at, updated_at FROM conversations c
            WHERE c.id = $1
              AND EXISTS (SELECT 1 FROM conversation_participants WHERE conversation_id = c.id AND user_id = $2)
            "#,
            id.as_uuid(),
            actor_id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        row.map(|row| {
            Ok(Conversation {
                id: ConversationId::from_uuid(row.id),
                kind: parse_kind(&row.kind)?,
                name: row.name.map(ConversationName::from_stored),
                creator_id: UserId::from_uuid(row.creator_id),
                store_id: row.store_id.map(StoreId::from_uuid),
                created_at: row.created_at,
                updated_at: row.updated_at,
            })
        })
        .transpose()
    }

    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<Conversation>, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT c.id, c.kind, c.name, c.creator_id, c.store_id, c.created_at, c.updated_at FROM conversations c
            JOIN conversation_participants p ON p.conversation_id = c.id
            WHERE p.user_id = $1
            ORDER BY c.updated_at DESC
            "#,
            user_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        rows.into_iter()
            .map(|row| {
                Ok(Conversation {
                    id: ConversationId::from_uuid(row.id),
                    kind: parse_kind(&row.kind)?,
                    name: row.name.map(ConversationName::from_stored),
                    creator_id: UserId::from_uuid(row.creator_id),
                    store_id: row.store_id.map(StoreId::from_uuid),
                    created_at: row.created_at,
                    updated_at: row.updated_at,
                })
            })
            .collect()
    }

    async fn list_summaries_for_user(
        &self,
        user_id: UserId,
    ) -> Result<Vec<ConversationSummary>, DomainError> {
        // One query for the whole list. The "other person" is the earliest
        // other participant of a direct conversation; the last message is the
        // newest undeleted one; unread is other people's undeleted messages
        // after the caller's read cursor (all of them with no cursor).
        let rows = sqlx::query!(
            r#"
            SELECT c.id, c.kind, c.name, c.creator_id, c.store_id, c.created_at, c.updated_at,
                   (SELECT COUNT(*) FROM conversation_participants cp
                     WHERE cp.conversation_id = c.id) AS "participant_count!",
                   op.user_id AS "other_id?", ou.first_name AS "other_first_name?",
                   ou.last_name AS "other_last_name?", ou.profile_image_id AS "other_image_id?",
                   lm.id AS "last_id?", lm.sender_id AS "last_sender_id?",
                   lm.message_kind AS "last_kind?", lm.body AS "last_body?",
                   lm.created_at AS "last_created_at?",
                   lm.delivered_at AS "last_delivered_at?", lm.read_at AS "last_read_at?",
                   (SELECT COUNT(*) FROM messages m
                     WHERE m.conversation_id = c.id
                       AND m.deleted_at IS NULL
                       AND m.sender_id <> $1
                       AND m.created_at > COALESCE(
                           (SELECT rm.created_at
                              FROM conversation_read_state rs
                              JOIN messages rm ON rm.id = rs.last_read_message_id
                             WHERE rs.conversation_id = c.id AND rs.user_id = $1),
                           'epoch'::timestamptz)) AS "unread_count!",
                   s.name AS "store_name?", s.owner_user_id AS "store_owner_id?",
                   (SELECT ca.assigned_to FROM chat_assignments ca
                     WHERE ca.conversation_id = c.id AND ca.status = 'active') AS "assigned_to?"
            FROM conversation_participants me
            JOIN conversations c ON c.id = me.conversation_id
            LEFT JOIN LATERAL (
                SELECT cp.user_id FROM conversation_participants cp
                 WHERE c.kind = 'direct' AND cp.conversation_id = c.id AND cp.user_id <> $1
                 ORDER BY cp.joined_at, cp.user_id
                 LIMIT 1
            ) op ON TRUE
            LEFT JOIN users ou ON ou.id = op.user_id
            LEFT JOIN LATERAL (
                SELECT m.id, m.sender_id, m.message_kind, m.body, m.created_at,
                       r.delivered_at, r.read_at
                  FROM messages m
                  LEFT JOIN message_receipts r ON r.message_id = m.id
                 WHERE m.conversation_id = c.id AND m.deleted_at IS NULL
                 ORDER BY m.created_at DESC, m.id DESC
                 LIMIT 1
            ) lm ON TRUE
            LEFT JOIN stores s ON s.id = c.store_id
            WHERE me.user_id = $1
            ORDER BY COALESCE(lm.created_at, c.created_at) DESC, c.id DESC
            "#,
            user_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        // Group members for every group row in one more query, not one per
        // group: the first GROUP_PARTICIPANTS_IN_LIST of each, earliest joined
        // first, with the same name and image fields as `other_participant`.
        let group_ids: Vec<uuid::Uuid> = rows
            .iter()
            .filter(|row| row.kind == "group")
            .map(|row| row.id)
            .collect();
        let member_rows = sqlx::query!(
            r#"
            SELECT m.conversation_id, m.user_id, u.first_name, u.last_name, u.profile_image_id
            FROM (
                SELECT conversation_id, user_id,
                       ROW_NUMBER() OVER (PARTITION BY conversation_id
                                          ORDER BY joined_at, user_id) AS rn
                  FROM conversation_participants
                 WHERE conversation_id = ANY($1)
            ) m
            JOIN users u ON u.id = m.user_id
            WHERE m.rn <= $2
            ORDER BY m.conversation_id, m.rn
            "#,
            &group_ids,
            GROUP_PARTICIPANTS_IN_LIST,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        let mut members: std::collections::HashMap<uuid::Uuid, Vec<ConversationPerson>> =
            std::collections::HashMap::new();
        for member in member_rows {
            members
                .entry(member.conversation_id)
                .or_default()
                .push(ConversationPerson {
                    id: UserId::from_uuid(member.user_id),
                    first_name: member.first_name,
                    last_name: member.last_name,
                    profile_image_id: member.profile_image_id,
                });
        }

        let count = |n: i64, what: &str| {
            u32::try_from(n).map_err(|_| DomainError::Storage(format!("{what} out of range")))
        };
        rows.into_iter()
            .map(|row| {
                let last_message = match (row.last_id, row.last_sender_id, row.last_kind) {
                    (Some(id), Some(sender), Some(kind)) => Some(ConversationLastMessage {
                        id: MessageId::from_uuid(id),
                        sender_id: UserId::from_uuid(sender),
                        kind: MessageKind::parse(&kind).ok_or_else(|| {
                            DomainError::Storage(format!("unknown message kind: {kind}"))
                        })?,
                        body: row.last_body.unwrap_or_default(),
                        created_at: row.last_created_at.unwrap_or(row.created_at),
                        status: ReceiptStatus::of(
                            row.last_delivered_at
                                .map(|delivered_at| MessageReceipt {
                                    delivered_at,
                                    read_at: row.last_read_at,
                                })
                                .as_ref(),
                        ),
                    }),
                    _ => None,
                };
                Ok(ConversationSummary {
                    conversation: Conversation {
                        id: ConversationId::from_uuid(row.id),
                        kind: parse_kind(&row.kind)?,
                        name: row.name.map(ConversationName::from_stored),
                        creator_id: UserId::from_uuid(row.creator_id),
                        store_id: row.store_id.map(StoreId::from_uuid),
                        created_at: row.created_at,
                        updated_at: row.updated_at,
                    },
                    participants: members.remove(&row.id).unwrap_or_default(),
                    participant_count: count(row.participant_count, "participant count")?,
                    other_participant: row.other_id.map(|id| ConversationPerson {
                        id: UserId::from_uuid(id),
                        first_name: row.other_first_name,
                        last_name: row.other_last_name,
                        profile_image_id: row.other_image_id,
                    }),
                    last_message,
                    unread_count: count(row.unread_count, "unread count")?,
                    store: row
                        .store_id
                        .zip(row.store_name)
                        .zip(row.store_owner_id)
                        .map(|((id, name), owner)| ConversationStoreContext {
                            id: StoreId::from_uuid(id),
                            name,
                            owner_user_id: UserId::from_uuid(owner),
                        }),
                    assigned_to: row.assigned_to.map(UserId::from_uuid),
                })
            })
            .collect()
    }

    async fn list_groups_for_user(
        &self,
        user_id: UserId,
    ) -> Result<Vec<Conversation>, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT c.id, c.kind, c.name, c.creator_id, c.store_id, c.created_at, c.updated_at FROM conversations c
            JOIN conversation_participants p ON p.conversation_id = c.id
            WHERE p.user_id = $1 AND c.kind = 'group'
            ORDER BY c.updated_at DESC
            "#,
            user_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        rows.into_iter()
            .map(|row| {
                Ok(Conversation {
                    id: ConversationId::from_uuid(row.id),
                    kind: parse_kind(&row.kind)?,
                    name: row.name.map(ConversationName::from_stored),
                    creator_id: UserId::from_uuid(row.creator_id),
                    store_id: row.store_id.map(StoreId::from_uuid),
                    created_at: row.created_at,
                    updated_at: row.updated_at,
                })
            })
            .collect()
    }

    async fn list_participants(
        &self,
        id: ConversationId,
    ) -> Result<Vec<ConversationParticipant>, DomainError> {
        let rows = sqlx::query!(
            "SELECT conversation_id, user_id, joined_at FROM conversation_participants WHERE conversation_id = $1 ORDER BY joined_at ASC",
            id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(rows
            .into_iter()
            .map(|row| ConversationParticipant {
                conversation_id: ConversationId::from_uuid(row.conversation_id),
                user_id: UserId::from_uuid(row.user_id),
                joined_at: row.joined_at,
            })
            .collect())
    }

    async fn is_participant(
        &self,
        id: ConversationId,
        user_id: UserId,
    ) -> Result<bool, DomainError> {
        let row = sqlx::query!(
            r#"SELECT EXISTS(SELECT 1 FROM conversation_participants WHERE conversation_id = $1 AND user_id = $2) AS "exists!""#,
            id.as_uuid(),
            user_id.as_uuid(),
        )
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(row.exists)
    }

    async fn add_participant(
        &self,
        participant: &ConversationParticipant,
    ) -> Result<(), DomainError> {
        sqlx::query!(
            "INSERT INTO conversation_participants (conversation_id, user_id, joined_at) VALUES ($1, $2, $3)",
            participant.conversation_id.as_uuid(),
            participant.user_id.as_uuid(),
            participant.joined_at,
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
    use chrono::DateTime;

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

    fn t0() -> DateTime<chrono::Utc> {
        DateTime::from_timestamp(1_700_000_000, 0).unwrap()
    }

    fn direct(
        id: ConversationId,
        a: UserId,
        b: UserId,
    ) -> (Conversation, [ConversationParticipant; 2]) {
        Conversation::create_direct(id, a, b, t0()).unwrap()
    }

    fn group(
        id: ConversationId,
        creator: UserId,
        others: Vec<UserId>,
    ) -> (Conversation, Vec<ConversationParticipant>) {
        Conversation::create_group(
            id,
            creator,
            ConversationName::parse("Test group").unwrap(),
            others,
            t0(),
        )
        .unwrap()
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn create_persists_a_direct_conversation_with_exactly_two_participants(pool: PgPool) {
        let a = UserId::generate();
        let b = UserId::generate();
        insert_user(&pool, a, "+2348010000001").await;
        insert_user(&pool, b, "+2348010000002").await;
        let repo = PgConversationRepository::new(pool);
        let (conversation, participants) = direct(ConversationId::generate(), a, b);

        repo.create(&conversation, &participants).await.unwrap();

        let stored = repo.list_participants(conversation.id).await.unwrap();
        assert_eq!(stored.len(), 2);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn create_persists_a_group_conversation_with_n_participants(pool: PgPool) {
        let creator = UserId::generate();
        let b = UserId::generate();
        let c = UserId::generate();
        insert_user(&pool, creator, "+2348010000001").await;
        insert_user(&pool, b, "+2348010000002").await;
        insert_user(&pool, c, "+2348010000003").await;
        let repo = PgConversationRepository::new(pool);
        let (conversation, participants) = group(ConversationId::generate(), creator, vec![b, c]);

        repo.create(&conversation, &participants).await.unwrap();

        let stored = repo.list_participants(conversation.id).await.unwrap();
        assert_eq!(stored.len(), 3);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_direct_between_ignores_argument_order(pool: PgPool) {
        let a = UserId::generate();
        let b = UserId::generate();
        insert_user(&pool, a, "+2348010000001").await;
        insert_user(&pool, b, "+2348010000002").await;
        let repo = PgConversationRepository::new(pool);
        let (conversation, participants) = direct(ConversationId::generate(), a, b);
        repo.create(&conversation, &participants).await.unwrap();

        let found_ab = repo.find_direct_between(a, b).await.unwrap().unwrap();
        let found_ba = repo.find_direct_between(b, a).await.unwrap().unwrap();

        assert_eq!(found_ab.id, conversation.id);
        assert_eq!(found_ba.id, conversation.id);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_direct_between_returns_none_for_a_pair_with_no_direct_conversation(pool: PgPool) {
        let a = UserId::generate();
        let b = UserId::generate();
        insert_user(&pool, a, "+2348010000001").await;
        insert_user(&pool, b, "+2348010000002").await;
        let repo = PgConversationRepository::new(pool);

        let found = repo.find_direct_between(a, b).await.unwrap();

        assert!(found.is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_direct_between_does_not_match_a_shared_group(pool: PgPool) {
        let a = UserId::generate();
        let b = UserId::generate();
        insert_user(&pool, a, "+2348010000001").await;
        insert_user(&pool, b, "+2348010000002").await;
        let repo = PgConversationRepository::new(pool);
        let (conversation, participants) = group(ConversationId::generate(), a, vec![b]);
        repo.create(&conversation, &participants).await.unwrap();

        let found = repo.find_direct_between(a, b).await.unwrap();

        assert!(found.is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_for_participant_covers_participant_non_participant_and_nonexistent(pool: PgPool) {
        let a = UserId::generate();
        let stranger = UserId::generate();
        insert_user(&pool, a, "+2348010000001").await;
        insert_user(&pool, stranger, "+2348010000002").await;
        let other = UserId::generate();
        insert_user(&pool, other, "+2348010000003").await;
        let repo = PgConversationRepository::new(pool);
        let (conversation, participants) = group(ConversationId::generate(), a, vec![other]);
        repo.create(&conversation, &participants).await.unwrap();

        let as_participant = repo.find_for_participant(conversation.id, a).await.unwrap();
        assert!(as_participant.is_some());

        let as_stranger = repo
            .find_for_participant(conversation.id, stranger)
            .await
            .unwrap();
        assert!(as_stranger.is_none());

        let nonexistent = repo
            .find_for_participant(ConversationId::generate(), a)
            .await
            .unwrap();
        assert!(nonexistent.is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn list_for_user_returns_only_conversations_the_user_is_in(pool: PgPool) {
        let a = UserId::generate();
        let b = UserId::generate();
        let c = UserId::generate();
        insert_user(&pool, a, "+2348010000001").await;
        insert_user(&pool, b, "+2348010000002").await;
        insert_user(&pool, c, "+2348010000003").await;
        let repo = PgConversationRepository::new(pool);
        let (mine, mine_p) = direct(ConversationId::generate(), a, b);
        repo.create(&mine, &mine_p).await.unwrap();
        let (not_mine, not_mine_p) = direct(ConversationId::generate(), b, c);
        repo.create(&not_mine, &not_mine_p).await.unwrap();

        let result = repo.list_for_user(a).await.unwrap();

        assert_eq!(result.len(), 1);
        assert_eq!(result[0].id, mine.id);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn list_groups_for_user_excludes_direct_and_unjoined_groups(pool: PgPool) {
        let a = UserId::generate();
        let b = UserId::generate();
        let c = UserId::generate();
        insert_user(&pool, a, "+2348010000001").await;
        insert_user(&pool, b, "+2348010000002").await;
        insert_user(&pool, c, "+2348010000003").await;
        let repo = PgConversationRepository::new(pool);
        let (direct, direct_participants) = direct(ConversationId::generate(), a, b);
        repo.create(&direct, &direct_participants).await.unwrap();
        let (mine, mine_participants) = group(ConversationId::generate(), a, vec![b]);
        repo.create(&mine, &mine_participants).await.unwrap();
        let (not_mine, not_mine_participants) = group(ConversationId::generate(), b, vec![c]);
        repo.create(&not_mine, &not_mine_participants)
            .await
            .unwrap();

        let groups = repo.list_groups_for_user(a).await.unwrap();

        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].id, mine.id);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn add_participant_is_reflected_by_list_participants(pool: PgPool) {
        let creator = UserId::generate();
        let other = UserId::generate();
        let new_member = UserId::generate();
        insert_user(&pool, creator, "+2348010000001").await;
        insert_user(&pool, other, "+2348010000002").await;
        insert_user(&pool, new_member, "+2348010000003").await;
        let repo = PgConversationRepository::new(pool);
        let (conversation, participants) = group(ConversationId::generate(), creator, vec![other]);
        repo.create(&conversation, &participants).await.unwrap();

        repo.add_participant(&ConversationParticipant::new(
            conversation.id,
            new_member,
            t0(),
        ))
        .await
        .unwrap();

        let stored = repo.list_participants(conversation.id).await.unwrap();
        assert_eq!(stored.len(), 3);
        assert!(stored.iter().any(|p| p.user_id == new_member));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn is_participant_true_and_false_cases(pool: PgPool) {
        let a = UserId::generate();
        let stranger = UserId::generate();
        insert_user(&pool, a, "+2348010000001").await;
        insert_user(&pool, stranger, "+2348010000002").await;
        let other = UserId::generate();
        insert_user(&pool, other, "+2348010000003").await;
        let repo = PgConversationRepository::new(pool);
        let (conversation, participants) = group(ConversationId::generate(), a, vec![other]);
        repo.create(&conversation, &participants).await.unwrap();

        assert!(repo.is_participant(conversation.id, a).await.unwrap());
        assert!(!repo
            .is_participant(conversation.id, stranger)
            .await
            .unwrap());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn deleting_the_creator_cascades_the_whole_conversation(pool: PgPool) {
        let creator = UserId::generate();
        let other = UserId::generate();
        insert_user(&pool, creator, "+2348010000001").await;
        insert_user(&pool, other, "+2348010000002").await;
        let repo = PgConversationRepository::new(pool);
        let (conversation, participants) = group(ConversationId::generate(), creator, vec![other]);
        repo.create(&conversation, &participants).await.unwrap();
        sqlx::query!(
            "INSERT INTO messages (id, conversation_id, sender_id, body) VALUES ($1, $2, $3, 'hi')",
            uuid::Uuid::new_v4(),
            conversation.id.as_uuid(),
            other.as_uuid(),
        )
        .execute(&repo.pool)
        .await
        .unwrap();

        sqlx::query!("DELETE FROM users WHERE id = $1", creator.as_uuid())
            .execute(&repo.pool)
            .await
            .unwrap();

        let remaining_participants = repo.list_participants(conversation.id).await.unwrap();
        assert!(remaining_participants.is_empty());
        let remaining_messages = sqlx::query!(
            "SELECT COUNT(*) as \"count!\" FROM messages WHERE conversation_id = $1",
            conversation.id.as_uuid(),
        )
        .fetch_one(&repo.pool)
        .await
        .unwrap();
        assert_eq!(remaining_messages.count, 0);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn deleting_a_participants_user_removes_only_their_membership(pool: PgPool) {
        let creator = UserId::generate();
        let other = UserId::generate();
        insert_user(&pool, creator, "+2348010000001").await;
        insert_user(&pool, other, "+2348010000002").await;
        let repo = PgConversationRepository::new(pool);
        let (conversation, participants) = group(ConversationId::generate(), creator, vec![other]);
        repo.create(&conversation, &participants).await.unwrap();

        sqlx::query!("DELETE FROM users WHERE id = $1", other.as_uuid())
            .execute(&repo.pool)
            .await
            .unwrap();

        let remaining = repo.list_participants(conversation.id).await.unwrap();
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].user_id, creator);
    }

    async fn insert_message(
        pool: &PgPool,
        conversation: ConversationId,
        sender: UserId,
        body: &str,
        secs: i64,
    ) -> uuid::Uuid {
        let id = uuid::Uuid::new_v4();
        sqlx::query!(
            "INSERT INTO messages (id, conversation_id, sender_id, body, created_at)
             VALUES ($1, $2, $3, $4, '2026-09-01T10:00:00Z'::timestamptz + make_interval(secs => $5))",
            id,
            conversation.as_uuid(),
            sender.as_uuid(),
            body,
            secs as f64,
        )
        .execute(pool)
        .await
        .unwrap();
        id
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_group_summary_lists_its_members_and_a_direct_one_does_not(pool: PgPool) {
        let creator = UserId::generate();
        let ada = UserId::generate();
        let bola = UserId::generate();
        insert_user(&pool, creator, "+2348010000001").await;
        insert_user(&pool, ada, "+2348010000002").await;
        insert_user(&pool, bola, "+2348010000003").await;
        sqlx::query!(
            "UPDATE users SET first_name = 'Ada', last_name = 'Okafor', profile_image_id = 'img-ada' WHERE id = $1",
            ada.as_uuid()
        )
        .execute(&pool)
        .await
        .unwrap();
        let repo = PgConversationRepository::new(pool);
        let (grp, members) = group(ConversationId::generate(), creator, vec![ada, bola]);
        repo.create(&grp, &members).await.unwrap();
        let (dm, dm_members) = direct(ConversationId::generate(), creator, ada);
        repo.create(&dm, &dm_members).await.unwrap();

        let rows = repo.list_summaries_for_user(creator).await.unwrap();
        let group_row = rows.iter().find(|r| r.conversation.id == grp.id).unwrap();
        let direct_row = rows.iter().find(|r| r.conversation.id == dm.id).unwrap();

        assert_eq!(group_row.participant_count, 3);
        assert_eq!(group_row.participants.len(), 3);
        let ada_entry = group_row
            .participants
            .iter()
            .find(|p| p.id == ada)
            .expect("ada is listed");
        assert_eq!(ada_entry.first_name.as_deref(), Some("Ada"));
        assert_eq!(ada_entry.profile_image_id.as_deref(), Some("img-ada"));
        assert!(group_row.other_participant.is_none());
        assert!(direct_row.participants.is_empty());
        assert!(direct_row.other_participant.is_some());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn summaries_carry_the_other_person_last_message_unread_and_store_newest_first(
        pool: PgPool,
    ) {
        let me = UserId::generate();
        let ada = UserId::generate();
        let shop_owner = UserId::generate();
        insert_user(&pool, me, "+2348010000001").await;
        insert_user(&pool, ada, "+2348010000002").await;
        insert_user(&pool, shop_owner, "+2348010000003").await;
        sqlx::query!(
            "UPDATE users SET first_name = 'Ada', last_name = 'Okafor', profile_image_id = 'img-1' WHERE id = $1",
            ada.as_uuid()
        )
        .execute(&pool)
        .await
        .unwrap();
        let store = StoreId::generate();
        sqlx::query!(
            "INSERT INTO stores (id, owner_user_id, name, store_type, status, created_at, updated_at)
             VALUES ($1, $2, 'Ada Fabrics', 'product', 'active', now(), now())",
            store.as_uuid(),
            shop_owner.as_uuid()
        )
        .execute(&pool)
        .await
        .unwrap();

        let repo = PgConversationRepository::new(pool.clone());
        let (with_ada, with_ada_p) = direct(ConversationId::generate(), me, ada);
        repo.create(&with_ada, &with_ada_p).await.unwrap();
        let (mut with_store, with_store_p) = direct(ConversationId::generate(), me, shop_owner);
        with_store.store_id = Some(store);
        repo.create(&with_store, &with_store_p).await.unwrap();
        let quiet_friend = UserId::generate();
        insert_user(&pool, quiet_friend, "+2348010000004").await;
        let (empty, empty_p) = direct(ConversationId::generate(), me, quiet_friend);
        repo.create(&empty, &empty_p).await.unwrap();

        // Ada: one read message, one unread, one mine, one deleted (newest).
        let read = insert_message(&pool, with_ada.id, ada, "hi", 10).await;
        insert_message(&pool, with_ada.id, ada, "you there", 20).await;
        insert_message(&pool, with_ada.id, me, "yes", 30).await;
        let gone = insert_message(&pool, with_ada.id, ada, "oops", 40).await;
        sqlx::query!("UPDATE messages SET deleted_at = now() WHERE id = $1", gone)
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query!(
            "INSERT INTO conversation_read_state (conversation_id, user_id, last_read_message_id, read_at)
             VALUES ($1, $2, $3, now())",
            with_ada.id.as_uuid(),
            me.as_uuid(),
            read
        )
        .execute(&pool)
        .await
        .unwrap();
        // The store chat has the newest message, never read.
        insert_message(&pool, with_store.id, shop_owner, "welcome", 100).await;

        let rows = repo.list_summaries_for_user(me).await.unwrap();
        let ids: Vec<_> = rows.iter().map(|r| r.conversation.id).collect();
        assert_eq!(
            ids,
            vec![with_store.id, with_ada.id, empty.id],
            "newest activity first"
        );

        let ada_row = &rows[1];
        let person = ada_row.other_participant.as_ref().unwrap();
        assert_eq!(person.id, ada);
        assert_eq!(person.first_name.as_deref(), Some("Ada"));
        assert_eq!(person.profile_image_id.as_deref(), Some("img-1"));
        assert_eq!(ada_row.participant_count, 2);
        assert_eq!(
            ada_row.last_message.as_ref().unwrap().body,
            "yes",
            "the deleted one is skipped"
        );
        assert_eq!(
            ada_row.unread_count, 1,
            "only Ada's message after my cursor, not mine or the deleted one"
        );
        assert!(ada_row.store.is_none());

        let store_row = &rows[0];
        let ctx = store_row.store.as_ref().unwrap();
        assert_eq!(
            (ctx.id, ctx.name.as_str(), ctx.owner_user_id),
            (store, "Ada Fabrics", shop_owner)
        );
        assert_eq!(
            store_row.unread_count, 1,
            "no cursor: everything from others is unread"
        );

        let empty_row = &rows[2];
        assert!(empty_row.last_message.is_none());
        assert_eq!(empty_row.unread_count, 0);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn summaries_of_a_group_have_no_other_person_and_count_every_member(pool: PgPool) {
        let me = UserId::generate();
        let a = UserId::generate();
        let b = UserId::generate();
        for (u, n) in [
            (me, "+2348010000011"),
            (a, "+2348010000012"),
            (b, "+2348010000013"),
        ] {
            insert_user(&pool, u, n).await;
        }
        let repo = PgConversationRepository::new(pool.clone());
        let (group, members) = group(ConversationId::generate(), me, vec![a, b]);
        repo.create(&group, &members).await.unwrap();

        let rows = repo.list_summaries_for_user(a).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].participant_count, 3);
        assert!(rows[0].other_participant.is_none());
        assert_eq!(rows[0].conversation.kind, ConversationKind::Group);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_direct_for_store_matches_only_the_same_store_in_either_order(pool: PgPool) {
        let buyer = UserId::generate();
        let owner = UserId::generate();
        insert_user(&pool, buyer, "+2348010000021").await;
        insert_user(&pool, owner, "+2348010000022").await;
        let (shop, other_shop) = (StoreId::generate(), StoreId::generate());
        for store in [shop, other_shop] {
            sqlx::query!(
                "INSERT INTO stores (id, owner_user_id, name, store_type, status, created_at, updated_at)
                 VALUES ($1, $2, 'store', 'product', 'active', now(), now())",
                store.as_uuid(),
                owner.as_uuid()
            )
            .execute(&pool)
            .await
            .unwrap();
        }
        let repo = PgConversationRepository::new(pool);

        // A personal chat and a chat about `shop` between the same two people.
        let (personal, personal_p) = direct(ConversationId::generate(), buyer, owner);
        repo.create(&personal, &personal_p).await.unwrap();
        let (mut about_shop, about_shop_p) = direct(ConversationId::generate(), buyer, owner);
        about_shop.store_id = Some(shop);
        repo.create(&about_shop, &about_shop_p).await.unwrap();

        let found = repo
            .find_direct_for_store(buyer, owner, shop)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.id, about_shop.id);
        assert_eq!(found.store_id, Some(shop));
        let reversed = repo
            .find_direct_for_store(owner, buyer, shop)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(reversed.id, about_shop.id);

        assert!(
            repo.find_direct_for_store(buyer, owner, other_shop)
                .await
                .unwrap()
                .is_none(),
            "another store of the same owner is a different chat"
        );
        assert!(repo
            .find_direct_for_store(buyer, UserId::generate(), shop)
            .await
            .unwrap()
            .is_none());
    }
}

#[cfg(test)]
mod receipt_status_tests {
    use super::*;
    use crate::postgres::messaging::receipt_repository::fixture::Fixture;
    use crate::postgres::messaging::{PgMessageEngagementRepository, PgReceiptRepository};
    use kudicall_domain::messaging::{MessageEngagementRepository, ReceiptRepository};

    async fn status_for(
        pool: &PgPool,
        viewer: UserId,
        conversation: ConversationId,
    ) -> kudicall_domain::messaging::ReceiptStatus {
        PgConversationRepository::new(pool.clone())
            .list_summaries_for_user(viewer)
            .await
            .unwrap()
            .into_iter()
            .find(|s| s.conversation.id == conversation)
            .and_then(|s| s.last_message)
            .expect("conversation has a last message")
            .status
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn last_message_status_follows_sent_delivered_read(pool: PgPool) {
        use kudicall_domain::messaging::ReceiptStatus::{Delivered, Read, Sent};
        let f = Fixture::new(pool.clone()).await;
        let message = f.send(f.conversation, f.a, 1).await;
        assert_eq!(status_for(&pool, f.a, f.conversation).await, Sent);

        PgReceiptRepository::new(pool.clone())
            .acknowledge_delivery(f.conversation, f.b, &[message], f.at(5))
            .await
            .unwrap();
        assert_eq!(status_for(&pool, f.a, f.conversation).await, Delivered);
        assert_eq!(status_for(&pool, f.b, f.conversation).await, Delivered);

        PgMessageEngagementRepository::new(pool.clone())
            .advance_read(f.conversation, f.b, message, f.at(10))
            .await
            .unwrap();
        assert_eq!(status_for(&pool, f.a, f.conversation).await, Read);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn an_older_messages_receipt_never_upgrades_the_latest(pool: PgPool) {
        use kudicall_domain::messaging::ReceiptStatus::Sent;
        let f = Fixture::new(pool.clone()).await;
        let older = f.send(f.conversation, f.a, 1).await;
        let _newer = f.send(f.conversation, f.a, 2).await;

        PgReceiptRepository::new(pool.clone())
            .acknowledge_delivery(f.conversation, f.b, &[older], f.at(5))
            .await
            .unwrap();

        assert_eq!(status_for(&pool, f.a, f.conversation).await, Sent);
    }
}

//! `PgChatRequestRepository`: the Postgres adapter for chat requests, their
//! notified targets, and their pre-conversation messages.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{
    ChatRequestId, ChatRequestMessageId, ChatRequestTargetId, KeywordId, StoreCategoryId, StoreId,
    UserId,
};
use kudicall_domain::error::DomainError;
use kudicall_domain::messaging::{
    ChatRequest, ChatRequestMessage, ChatRequestRepository, ChatRequestStatus, ChatRequestTarget,
    ChatRequestTargetStatus, MessageBody,
};
use rust_decimal::Decimal;
use sqlx::PgPool;
use uuid::Uuid;

use crate::postgres::map_sqlx;

fn parse_status(raw: &str) -> Result<ChatRequestStatus, DomainError> {
    ChatRequestStatus::parse(raw)
        .ok_or_else(|| DomainError::Storage(format!("unknown chat request status: {raw}")))
}

fn parse_target_status(raw: &str) -> Result<ChatRequestTargetStatus, DomainError> {
    ChatRequestTargetStatus::parse(raw)
        .ok_or_else(|| DomainError::Storage(format!("unknown chat request target status: {raw}")))
}

struct RequestRow {
    id: Uuid,
    user_id: Uuid,
    keyword_id: Option<Uuid>,
    category_id: Option<Uuid>,
    status: String,
    assigned_store_id: Option<Uuid>,
    conversation_id: Option<Uuid>,
    expires_at: DateTime<Utc>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl RequestRow {
    fn into_request(self) -> Result<ChatRequest, DomainError> {
        Ok(ChatRequest {
            id: ChatRequestId::from_uuid(self.id),
            user_id: UserId::from_uuid(self.user_id),
            keyword_id: self.keyword_id.map(KeywordId::from_uuid),
            category_id: self.category_id.map(StoreCategoryId::from_uuid),
            status: parse_status(&self.status)?,
            assigned_store_id: self.assigned_store_id.map(StoreId::from_uuid),
            conversation_id: self
                .conversation_id
                .map(kudicall_common::ConversationId::from_uuid),
            expires_at: self.expires_at,
            created_at: self.created_at,
            updated_at: self.updated_at,
        })
    }
}

struct TargetRow {
    id: Uuid,
    request_id: Uuid,
    store_id: Uuid,
    score: Decimal,
    response_status: String,
    notified_at: DateTime<Utc>,
    responded_at: Option<DateTime<Utc>>,
}

impl TargetRow {
    fn into_target(self) -> Result<ChatRequestTarget, DomainError> {
        Ok(ChatRequestTarget {
            id: ChatRequestTargetId::from_uuid(self.id),
            request_id: ChatRequestId::from_uuid(self.request_id),
            store_id: StoreId::from_uuid(self.store_id),
            score: self.score,
            status: parse_target_status(&self.response_status)?,
            notified_at: self.notified_at,
            responded_at: self.responded_at,
        })
    }
}

struct MessageRow {
    id: Uuid,
    request_id: Uuid,
    message_text: String,
    created_at: DateTime<Utc>,
}

impl MessageRow {
    fn into_message(self) -> Result<ChatRequestMessage, DomainError> {
        Ok(ChatRequestMessage {
            id: ChatRequestMessageId::from_uuid(self.id),
            request_id: ChatRequestId::from_uuid(self.request_id),
            body: MessageBody::parse(&self.message_text)?,
            created_at: self.created_at,
        })
    }
}

/// Postgres-backed [`ChatRequestRepository`].
pub struct PgChatRequestRepository {
    pool: PgPool,
}

impl PgChatRequestRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl ChatRequestRepository for PgChatRequestRepository {
    async fn find_by_id(&self, id: ChatRequestId) -> Result<Option<ChatRequest>, DomainError> {
        let row = sqlx::query_as!(
            RequestRow,
            r#"
            SELECT id, user_id, keyword_id, category_id, status, assigned_store_id,
                conversation_id, expires_at, created_at, updated_at
            FROM chat_requests
            WHERE id = $1
            "#,
            id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;
        row.map(RequestRow::into_request).transpose()
    }

    async fn list_targets(
        &self,
        request_id: ChatRequestId,
    ) -> Result<Vec<ChatRequestTarget>, DomainError> {
        let rows = sqlx::query_as!(
            TargetRow,
            r#"
            SELECT id, request_id, store_id, score, response_status, notified_at, responded_at
            FROM chat_request_targets
            WHERE request_id = $1
            "#,
            request_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        rows.into_iter().map(TargetRow::into_target).collect()
    }

    async fn find_active(
        &self,
        user_id: UserId,
        keyword_id: Option<KeywordId>,
        category_id: Option<StoreCategoryId>,
        now: DateTime<Utc>,
    ) -> Result<Option<ChatRequest>, DomainError> {
        let row = sqlx::query_as!(
            RequestRow,
            r#"
            SELECT id, user_id, keyword_id, category_id, status, assigned_store_id,
                conversation_id, expires_at, created_at, updated_at
            FROM chat_requests
            WHERE user_id = $1
              AND status = 'pending'
              AND expires_at > $2
              AND keyword_id IS NOT DISTINCT FROM $3
              AND category_id IS NOT DISTINCT FROM $4
            ORDER BY created_at DESC
            LIMIT 1
            "#,
            user_id.as_uuid(),
            now,
            keyword_id.map(|k| k.as_uuid()),
            category_id.map(|c| c.as_uuid()),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;
        row.map(RequestRow::into_request).transpose()
    }

    async fn find_category_targets(
        &self,
        category_id: StoreCategoryId,
        requester: UserId,
        cap: u32,
    ) -> Result<Vec<StoreId>, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT s.id
            FROM stores s
            JOIN store_category_assignments sca ON sca.store_id = s.id
            WHERE sca.category_id = $1
              AND s.status = 'active'
              AND s.owner_user_id <> $2
            ORDER BY s.created_at, s.id
            LIMIT $3
            "#,
            category_id.as_uuid(),
            requester.as_uuid(),
            cap as i64,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(rows.into_iter().map(|r| StoreId::from_uuid(r.id)).collect())
    }

    async fn create(
        &self,
        request: &ChatRequest,
        targets: &[ChatRequestTarget],
        first_message: &ChatRequestMessage,
    ) -> Result<(), DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;

        sqlx::query!(
            r#"
            INSERT INTO chat_requests (
                id, user_id, keyword_id, category_id, status, expires_at, created_at, updated_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            "#,
            request.id.as_uuid(),
            request.user_id.as_uuid(),
            request.keyword_id.map(|k| k.as_uuid()),
            request.category_id.map(|c| c.as_uuid()),
            request.status.as_str(),
            request.expires_at,
            request.created_at,
            request.updated_at,
        )
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        for target in targets {
            sqlx::query!(
                r#"
                INSERT INTO chat_request_targets (
                    id, request_id, store_id, score, response_status, notified_at
                )
                VALUES ($1, $2, $3, $4, $5, $6)
                "#,
                target.id.as_uuid(),
                target.request_id.as_uuid(),
                target.store_id.as_uuid(),
                target.score,
                target.status.as_str(),
                target.notified_at,
            )
            .execute(&mut *tx)
            .await
            .map_err(map_sqlx)?;
        }

        sqlx::query!(
            r#"
            INSERT INTO chat_request_messages (id, request_id, message_text, created_at)
            VALUES ($1, $2, $3, $4)
            "#,
            first_message.id.as_uuid(),
            first_message.request_id.as_uuid(),
            first_message.body.as_str(),
            first_message.created_at,
        )
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        tx.commit().await.map_err(map_sqlx)?;
        Ok(())
    }

    async fn add_message(&self, message: &ChatRequestMessage) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO chat_request_messages (id, request_id, message_text, created_at)
            VALUES ($1, $2, $3, $4)
            "#,
            message.id.as_uuid(),
            message.request_id.as_uuid(),
            message.body.as_str(),
            message.created_at,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn list_messages(
        &self,
        request_id: ChatRequestId,
    ) -> Result<Vec<ChatRequestMessage>, DomainError> {
        let rows = sqlx::query_as!(
            MessageRow,
            r#"
            SELECT id, request_id, message_text, created_at
            FROM chat_request_messages
            WHERE request_id = $1
            ORDER BY created_at ASC
            "#,
            request_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        rows.into_iter().map(MessageRow::into_message).collect()
    }

    async fn list_for_user(
        &self,
        user_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<Vec<ChatRequest>, DomainError> {
        let rows = sqlx::query_as!(
            RequestRow,
            r#"
            SELECT id, user_id, keyword_id, category_id, status, assigned_store_id,
                conversation_id, expires_at, created_at, updated_at
            FROM chat_requests
            WHERE user_id = $1
              AND status = 'pending'
              AND expires_at > $2
            ORDER BY created_at DESC
            "#,
            user_id.as_uuid(),
            now,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        rows.into_iter().map(RequestRow::into_request).collect()
    }

    async fn list_for_store_owner(
        &self,
        user_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<Vec<(ChatRequest, StoreId)>, DomainError> {
        struct Row {
            id: Uuid,
            user_id: Uuid,
            keyword_id: Option<Uuid>,
            category_id: Option<Uuid>,
            status: String,
            assigned_store_id: Option<Uuid>,
            conversation_id: Option<Uuid>,
            expires_at: DateTime<Utc>,
            created_at: DateTime<Utc>,
            updated_at: DateTime<Utc>,
            target_store_id: Uuid,
        }
        let rows = sqlx::query_as!(
            Row,
            r#"
            SELECT DISTINCT
                r.id, r.user_id, r.keyword_id, r.category_id, r.status, r.assigned_store_id,
                r.conversation_id, r.expires_at, r.created_at, r.updated_at,
                t.store_id AS target_store_id
            FROM chat_requests r
            JOIN chat_request_targets t ON t.request_id = r.id
            JOIN store_team_members stm ON stm.store_id = t.store_id
            WHERE stm.user_id = $1
              AND r.status = 'pending'
              AND t.response_status = 'pending'
              AND r.expires_at > $2
            ORDER BY r.created_at DESC
            "#,
            user_id.as_uuid(),
            now,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        rows.into_iter()
            .map(|row| {
                let request = RequestRow {
                    id: row.id,
                    user_id: row.user_id,
                    keyword_id: row.keyword_id,
                    category_id: row.category_id,
                    status: row.status,
                    assigned_store_id: row.assigned_store_id,
                    conversation_id: row.conversation_id,
                    expires_at: row.expires_at,
                    created_at: row.created_at,
                    updated_at: row.updated_at,
                }
                .into_request()?;
                Ok((request, StoreId::from_uuid(row.target_store_id)))
            })
            .collect()
    }

    async fn list_for_store(
        &self,
        store_id: StoreId,
        now: DateTime<Utc>,
    ) -> Result<Vec<ChatRequest>, DomainError> {
        let rows = sqlx::query_as!(
            RequestRow,
            r#"
            SELECT DISTINCT r.id, r.user_id, r.keyword_id, r.category_id, r.status,
                r.assigned_store_id, r.conversation_id, r.expires_at, r.created_at, r.updated_at
            FROM chat_requests r
            JOIN chat_request_targets t ON t.request_id = r.id
            WHERE r.status = 'pending'
              AND t.response_status = 'pending'
              AND t.store_id = $1
              AND r.expires_at > $2
            ORDER BY r.created_at DESC
            "#,
            store_id.as_uuid(),
            now,
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;
        rows.into_iter().map(RequestRow::into_request).collect()
    }

    async fn accept(
        &self,
        request_id: ChatRequestId,
        store_id: StoreId,
        now: DateTime<Utc>,
    ) -> Result<Option<ChatRequest>, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;

        let row = sqlx::query_as!(
            RequestRow,
            r#"
            UPDATE chat_requests r
            SET status = 'assigned', assigned_store_id = $2, updated_at = $3
            WHERE r.id = $1
              AND r.status = 'pending'
              AND r.expires_at > $3
              AND EXISTS (
                  SELECT 1 FROM chat_request_targets t
                  WHERE t.request_id = r.id AND t.store_id = $2 AND t.response_status = 'pending'
              )
            RETURNING id, user_id, keyword_id, category_id, status, assigned_store_id,
                conversation_id, expires_at, created_at, updated_at
            "#,
            request_id.as_uuid(),
            store_id.as_uuid(),
            now,
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        let Some(row) = row else {
            tx.rollback().await.map_err(map_sqlx)?;
            return Ok(None);
        };

        sqlx::query!(
            r#"
            UPDATE chat_request_targets
            SET response_status = CASE WHEN store_id = $2 THEN 'accepted' ELSE 'expired' END,
                responded_at = CASE WHEN store_id = $2 THEN $3 ELSE responded_at END
            WHERE request_id = $1
            "#,
            request_id.as_uuid(),
            store_id.as_uuid(),
            now,
        )
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        tx.commit().await.map_err(map_sqlx)?;
        Ok(Some(row.into_request()?))
    }

    async fn save(&self, request: &ChatRequest) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            UPDATE chat_requests
            SET status = $2, assigned_store_id = $3, conversation_id = $4, updated_at = $5
            WHERE id = $1
            "#,
            request.id.as_uuid(),
            request.status.as_str(),
            request.assigned_store_id.map(|id| id.as_uuid()),
            request.conversation_id.map(|id| id.as_uuid()),
            request.updated_at,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn decline(
        &self,
        request_id: ChatRequestId,
        store_id: StoreId,
        now: DateTime<Utc>,
    ) -> Result<bool, DomainError> {
        let result = sqlx::query!(
            r#"
            UPDATE chat_request_targets
            SET response_status = 'expired', responded_at = $3
            WHERE request_id = $1 AND store_id = $2 AND response_status = 'pending'
            "#,
            request_id.as_uuid(),
            store_id.as_uuid(),
            now,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(result.rows_affected() > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kudicall_domain::messaging::{ChatRequest, ChatRequestTarget};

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

    async fn seed_team_member(pool: &PgPool, store_id: StoreId, user_id: UserId, role: &str) {
        sqlx::query!(
            "INSERT INTO store_team_members (store_id, user_id, role, created_at) VALUES ($1, $2, $3, now())",
            store_id.as_uuid(),
            user_id.as_uuid(),
            role,
        )
        .execute(pool)
        .await
        .unwrap();
    }

    async fn seed_keyword(pool: &PgPool, id: KeywordId) {
        sqlx::query!(
            "INSERT INTO keywords (id, name) VALUES ($1, 'Test keyword')",
            id.as_uuid(),
        )
        .execute(pool)
        .await
        .unwrap();
    }

    async fn seed_category(pool: &PgPool, id: StoreCategoryId) {
        sqlx::query!(
            "INSERT INTO store_categories (id, name) VALUES ($1, 'Test category')",
            id.as_uuid(),
        )
        .execute(pool)
        .await
        .unwrap();
    }

    async fn assign_category(pool: &PgPool, store_id: StoreId, category_id: StoreCategoryId) {
        sqlx::query!(
            "INSERT INTO store_category_assignments (store_id, category_id) VALUES ($1, $2)",
            store_id.as_uuid(),
            category_id.as_uuid(),
        )
        .execute(pool)
        .await
        .unwrap();
    }

    fn new_request(user_id: UserId, keyword_id: KeywordId, now: DateTime<Utc>) -> ChatRequest {
        ChatRequest::new(
            ChatRequestId::generate(),
            user_id,
            Some(keyword_id),
            None,
            now + chrono::Duration::minutes(10),
            now,
        )
        .unwrap()
    }

    fn new_target(
        request_id: ChatRequestId,
        store_id: StoreId,
        now: DateTime<Utc>,
    ) -> ChatRequestTarget {
        ChatRequestTarget::new(
            ChatRequestTargetId::generate(),
            request_id,
            store_id,
            rust_decimal::dec!(1.5),
            now,
        )
    }

    fn new_message(request_id: ChatRequestId, now: DateTime<Utc>) -> ChatRequestMessage {
        ChatRequestMessage::new(
            ChatRequestMessageId::generate(),
            request_id,
            "Do you have this in blue?",
            now,
        )
        .unwrap()
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn create_then_find_by_id_round_trips(pool: PgPool) {
        let customer = UserId::generate();
        let owner = UserId::generate();
        let store_id = StoreId::generate();
        let keyword_id = KeywordId::generate();
        seed_user(&pool, customer).await;
        seed_user(&pool, owner).await;
        seed_store(&pool, store_id, owner).await;
        seed_keyword(&pool, keyword_id).await;

        let now = Utc::now();
        let request = new_request(customer, keyword_id, now);
        let target = new_target(request.id, store_id, now);
        let message = new_message(request.id, now);

        let repo = PgChatRequestRepository::new(pool);
        repo.create(&request, &[target], &message).await.unwrap();

        let found = repo.find_by_id(request.id).await.unwrap().unwrap();
        assert_eq!(found.id, request.id);
        assert_eq!(found.keyword_id, Some(keyword_id));
        assert_eq!(found.status, ChatRequestStatus::Pending);

        let targets = repo.list_targets(request.id).await.unwrap();
        assert_eq!(targets.len(), 1);
        assert_eq!(targets[0].store_id, store_id);

        let messages = repo.list_messages(request.id).await.unwrap();
        assert_eq!(messages.len(), 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_active_matches_the_same_keyword_only(pool: PgPool) {
        let customer = UserId::generate();
        let owner = UserId::generate();
        let store_id = StoreId::generate();
        let keyword_id = KeywordId::generate();
        let other_keyword_id = KeywordId::generate();
        seed_user(&pool, customer).await;
        seed_user(&pool, owner).await;
        seed_store(&pool, store_id, owner).await;
        seed_keyword(&pool, keyword_id).await;
        seed_keyword(&pool, other_keyword_id).await;

        let now = Utc::now();
        let request = new_request(customer, keyword_id, now);
        let target = new_target(request.id, store_id, now);
        let message = new_message(request.id, now);
        let repo = PgChatRequestRepository::new(pool);
        repo.create(&request, &[target], &message).await.unwrap();

        assert!(repo
            .find_active(customer, Some(keyword_id), None, now)
            .await
            .unwrap()
            .is_some());
        assert!(repo
            .find_active(customer, Some(other_keyword_id), None, now)
            .await
            .unwrap()
            .is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn accept_atomically_assigns_and_expires_other_targets(pool: PgPool) {
        let customer = UserId::generate();
        let owner_a = UserId::generate();
        let owner_b = UserId::generate();
        let store_a = StoreId::generate();
        let store_b = StoreId::generate();
        let keyword_id = KeywordId::generate();
        seed_user(&pool, customer).await;
        seed_user(&pool, owner_a).await;
        seed_user(&pool, owner_b).await;
        seed_store(&pool, store_a, owner_a).await;
        seed_store(&pool, store_b, owner_b).await;
        seed_keyword(&pool, keyword_id).await;

        let now = Utc::now();
        let request = new_request(customer, keyword_id, now);
        let target_a = new_target(request.id, store_a, now);
        let target_b = new_target(request.id, store_b, now);
        let message = new_message(request.id, now);
        let repo = PgChatRequestRepository::new(pool);
        repo.create(&request, &[target_a, target_b], &message)
            .await
            .unwrap();

        let accepted = repo
            .accept(request.id, store_a, now)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(accepted.status, ChatRequestStatus::Assigned);
        assert_eq!(accepted.assigned_store_id, Some(store_a));

        let targets = repo.list_targets(request.id).await.unwrap();
        let a = targets.iter().find(|t| t.store_id == store_a).unwrap();
        let b = targets.iter().find(|t| t.store_id == store_b).unwrap();
        assert_eq!(a.status, ChatRequestTargetStatus::Accepted);
        assert_eq!(b.status, ChatRequestTargetStatus::Expired);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_second_store_loses_the_accept_race(pool: PgPool) {
        let customer = UserId::generate();
        let owner_a = UserId::generate();
        let owner_b = UserId::generate();
        let store_a = StoreId::generate();
        let store_b = StoreId::generate();
        let keyword_id = KeywordId::generate();
        seed_user(&pool, customer).await;
        seed_user(&pool, owner_a).await;
        seed_user(&pool, owner_b).await;
        seed_store(&pool, store_a, owner_a).await;
        seed_store(&pool, store_b, owner_b).await;
        seed_keyword(&pool, keyword_id).await;

        let now = Utc::now();
        let request = new_request(customer, keyword_id, now);
        let target_a = new_target(request.id, store_a, now);
        let target_b = new_target(request.id, store_b, now);
        let message = new_message(request.id, now);
        let repo = PgChatRequestRepository::new(pool);
        repo.create(&request, &[target_a, target_b], &message)
            .await
            .unwrap();

        repo.accept(request.id, store_a, now).await.unwrap();
        let second = repo.accept(request.id, store_b, now).await.unwrap();
        assert!(second.is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn decline_marks_the_target_expired_and_is_idempotent_false_after(pool: PgPool) {
        let customer = UserId::generate();
        let owner = UserId::generate();
        let store_id = StoreId::generate();
        let keyword_id = KeywordId::generate();
        seed_user(&pool, customer).await;
        seed_user(&pool, owner).await;
        seed_store(&pool, store_id, owner).await;
        seed_keyword(&pool, keyword_id).await;

        let now = Utc::now();
        let request = new_request(customer, keyword_id, now);
        let target = new_target(request.id, store_id, now);
        let message = new_message(request.id, now);
        let repo = PgChatRequestRepository::new(pool);
        repo.create(&request, &[target], &message).await.unwrap();

        assert!(repo.decline(request.id, store_id, now).await.unwrap());
        assert!(!repo.decline(request.id, store_id, now).await.unwrap());

        let targets = repo.list_targets(request.id).await.unwrap();
        assert_eq!(targets[0].status, ChatRequestTargetStatus::Expired);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn list_for_store_owner_only_returns_the_users_own_stores(pool: PgPool) {
        let customer = UserId::generate();
        let owner = UserId::generate();
        let stranger = UserId::generate();
        let store_id = StoreId::generate();
        let keyword_id = KeywordId::generate();
        seed_user(&pool, customer).await;
        seed_user(&pool, owner).await;
        seed_user(&pool, stranger).await;
        seed_store(&pool, store_id, owner).await;
        seed_team_member(&pool, store_id, owner, "owner").await;
        seed_keyword(&pool, keyword_id).await;

        let now = Utc::now();
        let request = new_request(customer, keyword_id, now);
        let target = new_target(request.id, store_id, now);
        let message = new_message(request.id, now);
        let repo = PgChatRequestRepository::new(pool);
        repo.create(&request, &[target], &message).await.unwrap();

        let owner_rows = repo.list_for_store_owner(owner, now).await.unwrap();
        assert_eq!(owner_rows.len(), 1);
        assert_eq!(owner_rows[0].1, store_id);

        let stranger_rows = repo.list_for_store_owner(stranger, now).await.unwrap();
        assert!(stranger_rows.is_empty());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_category_targets_excludes_the_requesters_own_store(pool: PgPool) {
        let requester = UserId::generate();
        let other_owner = UserId::generate();
        let own_store = StoreId::generate();
        let other_store = StoreId::generate();
        let category_id = StoreCategoryId::generate();
        seed_user(&pool, requester).await;
        seed_user(&pool, other_owner).await;
        seed_store(&pool, own_store, requester).await;
        seed_store(&pool, other_store, other_owner).await;
        seed_category(&pool, category_id).await;
        assign_category(&pool, own_store, category_id).await;
        assign_category(&pool, other_store, category_id).await;

        let repo = PgChatRequestRepository::new(pool);
        let targets = repo
            .find_category_targets(category_id, requester, 10)
            .await
            .unwrap();
        assert_eq!(targets, vec![other_store]);
    }
}

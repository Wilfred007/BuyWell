//! `PgChatAssignmentRepository`: the Postgres adapter for chat assignments
//! and their history.

use async_trait::async_trait;
use kudicall_common::{ChatAssignmentId, ConversationId, StoreId, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::messaging::{
    AssignmentStatus, AssignmentType, ChatAssignment, ChatAssignmentRepository,
};
use sqlx::PgPool;

use crate::postgres::map_sqlx;

fn parse_status(raw: &str) -> Result<AssignmentStatus, DomainError> {
    AssignmentStatus::parse(raw)
        .ok_or_else(|| DomainError::Storage(format!("unknown assignment status: {raw}")))
}

fn parse_assignment_type(raw: &str) -> Result<AssignmentType, DomainError> {
    AssignmentType::parse(raw)
        .ok_or_else(|| DomainError::Storage(format!("unknown assignment type: {raw}")))
}

/// Postgres-backed [`ChatAssignmentRepository`].
pub struct PgChatAssignmentRepository {
    pool: PgPool,
}

impl PgChatAssignmentRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    async fn record_history(
        executor: &mut sqlx::PgConnection,
        conversation_id: ConversationId,
        from_user_id: Option<UserId>,
        to_user_id: Option<UserId>,
        assigned_by: Option<UserId>,
        assignment_type: AssignmentType,
        reason: Option<String>,
    ) -> Result<(), DomainError> {
        sqlx::query!(
            "INSERT INTO chat_assignment_history (conversation_id, from_user_id, to_user_id, assigned_by, assignment_type, reason) VALUES ($1, $2, $3, $4, $5, $6)",
            conversation_id.as_uuid(),
            from_user_id.map(|id| id.as_uuid()),
            to_user_id.map(|id| id.as_uuid()),
            assigned_by.map(|id| id.as_uuid()),
            assignment_type.as_str(),
            reason,
        )
        .execute(executor)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }
}

#[async_trait]
impl ChatAssignmentRepository for PgChatAssignmentRepository {
    async fn current(
        &self,
        conversation_id: ConversationId,
    ) -> Result<Option<ChatAssignment>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, conversation_id, store_id, assigned_to, assigned_by, assignment_type, status, assigned_at, resolved_at
            FROM chat_assignments
            WHERE conversation_id = $1 AND status = 'active'
            LIMIT 1
            "#,
            conversation_id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        row.map(|row| {
            Ok(ChatAssignment {
                id: ChatAssignmentId::from_uuid(row.id),
                conversation_id: ConversationId::from_uuid(row.conversation_id),
                store_id: StoreId::from_uuid(row.store_id),
                assigned_to: UserId::from_uuid(row.assigned_to),
                assigned_by: row.assigned_by.map(UserId::from_uuid),
                assignment_type: parse_assignment_type(&row.assignment_type)?,
                status: parse_status(&row.status)?,
                assigned_at: row.assigned_at,
                resolved_at: row.resolved_at,
            })
        })
        .transpose()
    }

    async fn create(&self, assignment: ChatAssignment) -> Result<(), DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;

        sqlx::query!(
            "INSERT INTO chat_assignments (id, conversation_id, store_id, assigned_to, assigned_by, assignment_type, status, assigned_at) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
            assignment.id.as_uuid(),
            assignment.conversation_id.as_uuid(),
            assignment.store_id.as_uuid(),
            assignment.assigned_to.as_uuid(),
            assignment.assigned_by.map(|id| id.as_uuid()),
            assignment.assignment_type.as_str(),
            assignment.status.as_str(),
            assignment.assigned_at,
        )
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        Self::record_history(
            &mut tx,
            assignment.conversation_id,
            None,
            Some(assignment.assigned_to),
            assignment.assigned_by,
            assignment.assignment_type,
            None,
        )
        .await?;

        tx.commit().await.map_err(map_sqlx)?;
        Ok(())
    }

    async fn transfer(
        &self,
        current_id: ChatAssignmentId,
        conversation_id: ConversationId,
        store_id: StoreId,
        to_user_id: UserId,
        requested_by: UserId,
        reason: String,
    ) -> Result<ChatAssignment, DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;

        let retired = sqlx::query!(
            "UPDATE chat_assignments SET status = 'transferred', updated_at = NOW() WHERE id = $1 AND status = 'active' RETURNING assigned_to",
            current_id.as_uuid(),
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx)?
        .ok_or(DomainError::ChatNotAssigned)?;

        let next_id = ChatAssignmentId::generate();
        let row = sqlx::query!(
            r#"
            INSERT INTO chat_assignments (id, conversation_id, store_id, assigned_to, assigned_by, assignment_type, status, assigned_at)
            VALUES ($1, $2, $3, $4, $5, 'transfer', 'active', NOW())
            RETURNING id, conversation_id, store_id, assigned_to, assigned_by, assignment_type, status, assigned_at, resolved_at
            "#,
            next_id.as_uuid(),
            conversation_id.as_uuid(),
            store_id.as_uuid(),
            to_user_id.as_uuid(),
            requested_by.as_uuid(),
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        Self::record_history(
            &mut tx,
            conversation_id,
            Some(UserId::from_uuid(retired.assigned_to)),
            Some(to_user_id),
            Some(requested_by),
            AssignmentType::Transfer,
            Some(reason),
        )
        .await?;

        tx.commit().await.map_err(map_sqlx)?;

        Ok(ChatAssignment {
            id: ChatAssignmentId::from_uuid(row.id),
            conversation_id: ConversationId::from_uuid(row.conversation_id),
            store_id: StoreId::from_uuid(row.store_id),
            assigned_to: UserId::from_uuid(row.assigned_to),
            assigned_by: row.assigned_by.map(UserId::from_uuid),
            assignment_type: parse_assignment_type(&row.assignment_type)?,
            status: parse_status(&row.status)?,
            assigned_at: row.assigned_at,
            resolved_at: row.resolved_at,
        })
    }

    async fn unassign(
        &self,
        current_id: ChatAssignmentId,
        conversation_id: ConversationId,
        requested_by: UserId,
    ) -> Result<(), DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;

        let retired = sqlx::query!(
            "UPDATE chat_assignments SET status = 'transferred', updated_at = NOW() WHERE id = $1 AND status = 'active' RETURNING assigned_to",
            current_id.as_uuid(),
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx)?
        .ok_or(DomainError::ChatNotAssigned)?;

        Self::record_history(
            &mut tx,
            conversation_id,
            Some(UserId::from_uuid(retired.assigned_to)),
            None,
            Some(requested_by),
            AssignmentType::Manual,
            None,
        )
        .await?;

        tx.commit().await.map_err(map_sqlx)?;
        Ok(())
    }

    async fn resolve(
        &self,
        current_id: ChatAssignmentId,
        requested_by: UserId,
    ) -> Result<(), DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;

        let retired = sqlx::query!(
            "UPDATE chat_assignments SET status = 'resolved', resolved_at = NOW(), updated_at = NOW() WHERE id = $1 AND status = 'active' RETURNING conversation_id, assigned_to",
            current_id.as_uuid(),
        )
        .fetch_optional(&mut *tx)
        .await
        .map_err(map_sqlx)?
        .ok_or(DomainError::ChatNotAssigned)?;

        Self::record_history(
            &mut tx,
            ConversationId::from_uuid(retired.conversation_id),
            Some(UserId::from_uuid(retired.assigned_to)),
            None,
            Some(requested_by),
            AssignmentType::Manual,
            None,
        )
        .await?;

        tx.commit().await.map_err(map_sqlx)?;
        Ok(())
    }

    async fn unassigned_for_store(
        &self,
        store_id: StoreId,
    ) -> Result<Vec<ConversationId>, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT c.id
            FROM conversations c
            WHERE c.store_id = $1
              AND NOT EXISTS (
                  SELECT 1 FROM chat_assignments ca
                  WHERE ca.conversation_id = c.id AND ca.status = 'active'
              )
            ORDER BY c.created_at ASC
            "#,
            store_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(rows
            .into_iter()
            .map(|row| ConversationId::from_uuid(row.id))
            .collect())
    }

    async fn assigned_to_user(
        &self,
        user_id: UserId,
        store_id: StoreId,
    ) -> Result<Vec<ConversationId>, DomainError> {
        let rows = sqlx::query!(
            "SELECT conversation_id FROM chat_assignments WHERE assigned_to = $1 AND store_id = $2 AND status = 'active' ORDER BY assigned_at DESC",
            user_id.as_uuid(),
            store_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(rows
            .into_iter()
            .map(|row| ConversationId::from_uuid(row.conversation_id))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use kudicall_domain::messaging::AssignmentStatus;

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

    async fn seed_store(pool: &PgPool, owner: UserId) -> StoreId {
        let store_id = StoreId::generate();
        sqlx::query!(
            "INSERT INTO stores (id, owner_user_id, name, store_type, status, created_at, updated_at) VALUES ($1, $2, 'store', 'product', 'active', now(), now())",
            store_id.as_uuid(),
            owner.as_uuid(),
        )
        .execute(pool)
        .await
        .unwrap();
        store_id
    }

    async fn seed_conversation(
        pool: &PgPool,
        creator: UserId,
        store_id: StoreId,
    ) -> ConversationId {
        let id = ConversationId::generate();
        sqlx::query!(
            "INSERT INTO conversations (id, kind, creator_id, store_id, created_at, updated_at) VALUES ($1, 'direct', $2, $3, now(), now())",
            id.as_uuid(),
            creator.as_uuid(),
            store_id.as_uuid(),
        )
        .execute(pool)
        .await
        .unwrap();
        id
    }

    async fn seed_team_member(pool: &PgPool, store_id: StoreId, user_id: UserId, role: &str) {
        sqlx::query!(
            "INSERT INTO store_team_members (store_id, user_id, role, created_at) VALUES ($1, $2, $3, $4)",
            store_id.as_uuid(),
            user_id.as_uuid(),
            role,
            Utc::now(),
        )
        .execute(pool)
        .await
        .unwrap();
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn create_then_current_round_trips(pool: PgPool) {
        let owner = UserId::generate();
        let staff = UserId::generate();
        seed_user(&pool, owner).await;
        seed_user(&pool, staff).await;
        let store_id = seed_store(&pool, owner).await;
        let conversation_id = seed_conversation(&pool, owner, store_id).await;
        seed_team_member(&pool, store_id, staff, "staff").await;

        let repo = PgChatAssignmentRepository::new(pool);
        let assignment = ChatAssignment::new(
            ChatAssignmentId::generate(),
            conversation_id,
            store_id,
            staff,
            Some(owner),
            AssignmentType::Manual,
            Utc::now(),
        );
        repo.create(assignment.clone()).await.unwrap();

        let found = repo.current(conversation_id).await.unwrap().unwrap();
        assert_eq!(found.assigned_to, staff);
        assert_eq!(found.status, AssignmentStatus::Active);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn transfer_retires_the_old_row_and_opens_a_new_one(pool: PgPool) {
        let owner = UserId::generate();
        let a = UserId::generate();
        let b = UserId::generate();
        seed_user(&pool, owner).await;
        seed_user(&pool, a).await;
        seed_user(&pool, b).await;
        let store_id = seed_store(&pool, owner).await;
        let conversation_id = seed_conversation(&pool, owner, store_id).await;
        seed_team_member(&pool, store_id, a, "staff").await;
        seed_team_member(&pool, store_id, b, "staff").await;

        let repo = PgChatAssignmentRepository::new(pool);
        let first = ChatAssignment::new(
            ChatAssignmentId::generate(),
            conversation_id,
            store_id,
            a,
            None,
            AssignmentType::Auto,
            Utc::now(),
        );
        repo.create(first.clone()).await.unwrap();

        let next = repo
            .transfer(
                first.id,
                conversation_id,
                store_id,
                b,
                owner,
                "handoff".to_string(),
            )
            .await
            .unwrap();

        assert_eq!(next.assigned_to, b);
        let current = repo.current(conversation_id).await.unwrap().unwrap();
        assert_eq!(current.id, next.id);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn unassign_clears_the_active_assignment(pool: PgPool) {
        let owner = UserId::generate();
        let staff = UserId::generate();
        seed_user(&pool, owner).await;
        seed_user(&pool, staff).await;
        let store_id = seed_store(&pool, owner).await;
        let conversation_id = seed_conversation(&pool, owner, store_id).await;
        seed_team_member(&pool, store_id, staff, "staff").await;

        let repo = PgChatAssignmentRepository::new(pool);
        let assignment = ChatAssignment::new(
            ChatAssignmentId::generate(),
            conversation_id,
            store_id,
            staff,
            None,
            AssignmentType::Auto,
            Utc::now(),
        );
        repo.create(assignment.clone()).await.unwrap();

        repo.unassign(assignment.id, conversation_id, owner)
            .await
            .unwrap();

        assert!(repo.current(conversation_id).await.unwrap().is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn resolve_clears_the_active_assignment(pool: PgPool) {
        let owner = UserId::generate();
        let staff = UserId::generate();
        seed_user(&pool, owner).await;
        seed_user(&pool, staff).await;
        let store_id = seed_store(&pool, owner).await;
        let conversation_id = seed_conversation(&pool, owner, store_id).await;
        seed_team_member(&pool, store_id, staff, "staff").await;

        let repo = PgChatAssignmentRepository::new(pool);
        let assignment = ChatAssignment::new(
            ChatAssignmentId::generate(),
            conversation_id,
            store_id,
            staff,
            None,
            AssignmentType::Auto,
            Utc::now(),
        );
        repo.create(assignment.clone()).await.unwrap();

        repo.resolve(assignment.id, staff).await.unwrap();

        assert!(repo.current(conversation_id).await.unwrap().is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn unassigned_for_store_excludes_actively_assigned_conversations(pool: PgPool) {
        let owner = UserId::generate();
        let staff = UserId::generate();
        seed_user(&pool, owner).await;
        seed_user(&pool, staff).await;
        let store_id = seed_store(&pool, owner).await;
        let assigned = seed_conversation(&pool, owner, store_id).await;
        let unassigned = seed_conversation(&pool, owner, store_id).await;
        seed_team_member(&pool, store_id, staff, "staff").await;

        let repo = PgChatAssignmentRepository::new(pool);
        let assignment = ChatAssignment::new(
            ChatAssignmentId::generate(),
            assigned,
            store_id,
            staff,
            None,
            AssignmentType::Auto,
            Utc::now(),
        );
        repo.create(assignment).await.unwrap();

        let result = repo.unassigned_for_store(store_id).await.unwrap();

        assert_eq!(result, vec![unassigned]);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn assigned_to_user_scopes_by_store(pool: PgPool) {
        let owner = UserId::generate();
        let staff = UserId::generate();
        seed_user(&pool, owner).await;
        seed_user(&pool, staff).await;
        let store_a = seed_store(&pool, owner).await;
        let store_b = seed_store(&pool, owner).await;
        let conv_a = seed_conversation(&pool, owner, store_a).await;
        let conv_b = seed_conversation(&pool, owner, store_b).await;
        seed_team_member(&pool, store_a, staff, "staff").await;
        seed_team_member(&pool, store_b, staff, "staff").await;

        let repo = PgChatAssignmentRepository::new(pool);
        repo.create(ChatAssignment::new(
            ChatAssignmentId::generate(),
            conv_a,
            store_a,
            staff,
            None,
            AssignmentType::Auto,
            Utc::now(),
        ))
        .await
        .unwrap();
        repo.create(ChatAssignment::new(
            ChatAssignmentId::generate(),
            conv_b,
            store_b,
            staff,
            None,
            AssignmentType::Auto,
            Utc::now(),
        ))
        .await
        .unwrap();

        let result = repo.assigned_to_user(staff, store_a).await.unwrap();

        assert_eq!(result, vec![conv_a]);
    }
}

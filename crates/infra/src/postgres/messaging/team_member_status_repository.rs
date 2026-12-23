//! `PgTeamMemberStatusRepository`: the Postgres adapter for team-member
//! chat presence and the team workload dashboard.

use async_trait::async_trait;
use kudicall_common::{StoreId, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::messaging::{TeamMemberStatusRepository, TeamMemberWorkload};
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`TeamMemberStatusRepository`].
pub struct PgTeamMemberStatusRepository {
    pool: PgPool,
}

impl PgTeamMemberStatusRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl TeamMemberStatusRepository for PgTeamMemberStatusRepository {
    async fn set_available_for_chats(
        &self,
        store_id: StoreId,
        user_id: UserId,
        is_available: bool,
    ) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO team_member_status (store_id, user_id, is_available_for_chats, updated_at)
            VALUES ($1, $2, $3, NOW())
            ON CONFLICT (store_id, user_id)
            DO UPDATE SET is_available_for_chats = $3, updated_at = NOW()
            "#,
            store_id.as_uuid(),
            user_id.as_uuid(),
            is_available,
        )
        .execute(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn workload_for_store(
        &self,
        store_id: StoreId,
    ) -> Result<Vec<TeamMemberWorkload>, DomainError> {
        let rows = sqlx::query!(
            r#"
            WITH workload AS (
                SELECT
                    stm.user_id,
                    COALESCE(u.first_name || ' ' || u.last_name, u.first_name, 'Unknown') AS user_name,
                    COALESCE(tms.is_online, false) AS is_online,
                    COALESCE(tms.is_available_for_chats, true) AS is_available_for_chats,
                    COALESCE((
                        SELECT COUNT(*) FROM chat_assignments ca
                        WHERE ca.assigned_to = stm.user_id AND ca.store_id = stm.store_id AND ca.status = 'active'
                    ), 0) AS active_chat_count
                FROM store_team_members stm
                JOIN users u ON u.id = stm.user_id
                LEFT JOIN team_member_status tms ON tms.store_id = stm.store_id AND tms.user_id = stm.user_id
                WHERE stm.store_id = $1
            )
            SELECT
                user_id AS "user_id!",
                user_name AS "user_name!",
                is_online AS "is_online!",
                is_available_for_chats AS "is_available_for_chats!",
                active_chat_count AS "active_chat_count!"
            FROM workload
            ORDER BY active_chat_count DESC
            "#,
            store_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        Ok(rows
            .into_iter()
            .map(|row| TeamMemberWorkload {
                user_id: UserId::from_uuid(row.user_id),
                user_name: row.user_name,
                active_chat_count: row.active_chat_count as u32,
                is_online: row.is_online,
                is_available_for_chats: row.is_available_for_chats,
            })
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use kudicall_common::ChatAssignmentId;

    async fn seed_user(pool: &PgPool, id: UserId, first_name: Option<&str>) {
        sqlx::query!(
            "INSERT INTO users (id, phone_number, first_name) VALUES ($1, $2, $3)",
            id.as_uuid(),
            format!("+234{}", &id.to_string()[..10]),
            first_name,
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
    async fn set_available_for_chats_upserts(pool: PgPool) {
        let owner = UserId::generate();
        let staff = UserId::generate();
        seed_user(&pool, owner, None).await;
        seed_user(&pool, staff, Some("Ada")).await;
        let store_id = seed_store(&pool, owner).await;
        seed_team_member(&pool, store_id, staff, "staff").await;

        let repo = PgTeamMemberStatusRepository::new(pool.clone());
        repo.set_available_for_chats(store_id, staff, false)
            .await
            .unwrap();

        let workload = repo.workload_for_store(store_id).await.unwrap();
        assert_eq!(workload.len(), 1);
        assert!(!workload[0].is_available_for_chats);

        repo.set_available_for_chats(store_id, staff, true)
            .await
            .unwrap();
        let workload = repo.workload_for_store(store_id).await.unwrap();
        assert!(workload[0].is_available_for_chats);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn workload_for_store_defaults_available_true_for_a_member_with_no_status_row(
        pool: PgPool,
    ) {
        let owner = UserId::generate();
        let staff = UserId::generate();
        seed_user(&pool, owner, None).await;
        seed_user(&pool, staff, Some("Ada")).await;
        let store_id = seed_store(&pool, owner).await;
        seed_team_member(&pool, store_id, staff, "staff").await;

        let repo = PgTeamMemberStatusRepository::new(pool);
        let workload = repo.workload_for_store(store_id).await.unwrap();

        assert_eq!(workload.len(), 1);
        assert_eq!(workload[0].user_name, "Ada");
        assert!(workload[0].is_available_for_chats);
        assert!(!workload[0].is_online);
        assert_eq!(workload[0].active_chat_count, 0);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn workload_counts_active_assignments_per_member(pool: PgPool) {
        let owner = UserId::generate();
        let staff = UserId::generate();
        seed_user(&pool, owner, None).await;
        seed_user(&pool, staff, Some("Ada")).await;
        let store_id = seed_store(&pool, owner).await;
        seed_team_member(&pool, store_id, staff, "staff").await;

        let conv_id = kudicall_common::ConversationId::generate();
        sqlx::query!(
            "INSERT INTO conversations (id, kind, creator_id, store_id, created_at, updated_at) VALUES ($1, 'direct', $2, $3, now(), now())",
            conv_id.as_uuid(),
            owner.as_uuid(),
            store_id.as_uuid(),
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query!(
            "INSERT INTO chat_assignments (id, conversation_id, store_id, assigned_to, assignment_type, status, assigned_at) VALUES ($1, $2, $3, $4, 'auto', 'active', now())",
            ChatAssignmentId::generate().as_uuid(),
            conv_id.as_uuid(),
            store_id.as_uuid(),
            staff.as_uuid(),
        )
        .execute(&pool)
        .await
        .unwrap();

        let repo = PgTeamMemberStatusRepository::new(pool);
        let workload = repo.workload_for_store(store_id).await.unwrap();

        assert_eq!(workload[0].active_chat_count, 1);
    }
}

//! `PgStoreTeamMemberRepository`: the Postgres adapter for read-only store
//! team-membership lookups.

use async_trait::async_trait;
use kudicall_common::{StoreId, UserId};
use kudicall_domain::commerce::{StoreTeamMember, StoreTeamMemberRepository, TeamRole};
use kudicall_domain::error::DomainError;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`StoreTeamMemberRepository`].
pub struct PgStoreTeamMemberRepository {
    pool: PgPool,
}

impl PgStoreTeamMemberRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl StoreTeamMemberRepository for PgStoreTeamMemberRepository {
    async fn find(
        &self,
        store_id: StoreId,
        user_id: UserId,
    ) -> Result<Option<StoreTeamMember>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT store_id, user_id, role, created_at
            FROM store_team_members
            WHERE store_id = $1 AND user_id = $2
            "#,
            store_id.as_uuid(),
            user_id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        let Some(row) = row else {
            return Ok(None);
        };
        let role = TeamRole::parse(&row.role)
            .ok_or_else(|| DomainError::Storage(format!("unknown team role: {}", row.role)))?;
        Ok(Some(StoreTeamMember {
            store_id: StoreId::from_uuid(row.store_id),
            user_id: UserId::from_uuid(row.user_id),
            role,
            created_at: row.created_at,
        }))
    }

    async fn list_by_store(&self, store_id: StoreId) -> Result<Vec<StoreTeamMember>, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT store_id, user_id, role, created_at
            FROM store_team_members
            WHERE store_id = $1
            ORDER BY created_at
            "#,
            store_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        rows.into_iter()
            .map(|row| {
                let role = TeamRole::parse(&row.role).ok_or_else(|| {
                    DomainError::Storage(format!("unknown team role: {}", row.role))
                })?;
                Ok(StoreTeamMember {
                    store_id: StoreId::from_uuid(row.store_id),
                    user_id: UserId::from_uuid(row.user_id),
                    role,
                    created_at: row.created_at,
                })
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;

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
            r#"
            INSERT INTO stores (id, owner_user_id, name, store_type, status, created_at, updated_at)
            VALUES ($1, $2, 'store', 'product', 'active', now(), now())
            "#,
            store_id.as_uuid(),
            owner.as_uuid(),
        )
        .execute(pool)
        .await
        .unwrap();
        store_id
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn finds_a_member(pool: PgPool) {
        let owner = UserId::generate();
        seed_user(&pool, owner).await;
        let store_id = seed_store(&pool, owner).await;
        sqlx::query!(
            "INSERT INTO store_team_members (store_id, user_id, role, created_at) VALUES ($1, $2, 'owner', $3)",
            store_id.as_uuid(),
            owner.as_uuid(),
            Utc::now(),
        )
        .execute(&pool)
        .await
        .unwrap();

        let repo = PgStoreTeamMemberRepository::new(pool);
        let found = repo.find(store_id, owner).await.unwrap().unwrap();
        assert_eq!(found.role, TeamRole::Owner);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn missing_membership_is_none(pool: PgPool) {
        let repo = PgStoreTeamMemberRepository::new(pool);
        let found = repo
            .find(StoreId::generate(), UserId::generate())
            .await
            .unwrap();
        assert!(found.is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn list_by_store_returns_every_member(pool: PgPool) {
        let owner = UserId::generate();
        let manager = UserId::generate();
        seed_user(&pool, owner).await;
        seed_user(&pool, manager).await;
        let store_id = seed_store(&pool, owner).await;
        for (user, role) in [(owner, "owner"), (manager, "manager")] {
            sqlx::query!(
                "INSERT INTO store_team_members (store_id, user_id, role, created_at) VALUES ($1, $2, $3, $4)",
                store_id.as_uuid(),
                user.as_uuid(),
                role,
                Utc::now(),
            )
            .execute(&pool)
            .await
            .unwrap();
        }

        let repo = PgStoreTeamMemberRepository::new(pool);
        let members = repo.list_by_store(store_id).await.unwrap();
        assert_eq!(members.len(), 2);
    }
}

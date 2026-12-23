//! `PgPresenceRelations`: the relationship reads behind presence
//! authorization. Plain `sqlx::query`: no money column is involved.

use async_trait::async_trait;
use kudicall_common::UserId;
use kudicall_domain::error::DomainError;
use kudicall_domain::presence::PresenceRelations;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`PresenceRelations`].
pub struct PgPresenceRelations {
    pool: PgPool,
}

impl PgPresenceRelations {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl PresenceRelations for PgPresenceRelations {
    async fn share_conversation(&self, a: UserId, b: UserId) -> Result<bool, DomainError> {
        // Direct conversations only, which includes store chats (a direct
        // conversation that carries a store id). Both users must be actual
        // participant accounts: a store id is not a participant, and store staff
        // who are not in the chat do not count. Group membership alone does not
        // authorise a lookup.
        sqlx::query_scalar(
            "SELECT EXISTS ( \
                 SELECT 1 FROM conversations c \
                 JOIN conversation_participants pa ON pa.conversation_id = c.id AND pa.user_id = $1 \
                 JOIN conversation_participants pb ON pb.conversation_id = c.id AND pb.user_id = $2 \
                 WHERE c.kind = 'direct')",
        )
        .bind(a.as_uuid())
        .bind(b.as_uuid())
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx)
    }

    async fn shares_presence(&self, user_id: UserId) -> Result<bool, DomainError> {
        // No row means sharing is on (ADR 0011).
        let off: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM user_presence_settings \
                            WHERE user_id = $1 AND share_presence = false)",
        )
        .bind(user_id.as_uuid())
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(!off)
    }

    async fn blocked_either_way(&self, a: UserId, b: UserId) -> Result<bool, DomainError> {
        sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM user_blocks \
                            WHERE (blocker_id = $1 AND blocked_id = $2) \
                               OR (blocker_id = $2 AND blocked_id = $1))",
        )
        .bind(a.as_uuid())
        .bind(b.as_uuid())
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx)
    }
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;
    use crate::postgres::privacy::fixture::user;

    /// A conversation of `kind` that `members` take part in.
    async fn conversation(pool: &PgPool, kind: &str, store: Option<Uuid>, members: &[UserId]) {
        let id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO conversations (id, kind, creator_id, store_id) VALUES ($1, $2, $3, $4)",
        )
        .bind(id)
        .bind(kind)
        .bind(members[0].as_uuid())
        .bind(store)
        .execute(pool)
        .await
        .unwrap();
        for m in members {
            sqlx::query(
                "INSERT INTO conversation_participants (conversation_id, user_id) VALUES ($1, $2)",
            )
            .bind(id)
            .bind(m.as_uuid())
            .execute(pool)
            .await
            .unwrap();
        }
    }

    async fn store(pool: &PgPool, owner: UserId) -> Uuid {
        let id = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO stores (id, owner_user_id, name, store_type, status, created_at, updated_at) \
             VALUES ($1, $2, 'Shop', 'product', 'active', now(), now())",
        )
        .bind(id)
        .bind(owner.as_uuid())
        .execute(pool)
        .await
        .unwrap();
        id
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_direct_conversation_connects_its_two_participants_both_ways(pool: PgPool) {
        let (a, b, c) = (
            user(&pool, 1).await,
            user(&pool, 2).await,
            user(&pool, 3).await,
        );
        conversation(&pool, "direct", None, &[a, b]).await;
        let rel = PgPresenceRelations::new(pool);
        assert!(rel.share_conversation(a, b).await.unwrap());
        assert!(rel.share_conversation(b, a).await.unwrap());
        assert!(!rel.share_conversation(a, c).await.unwrap());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_store_chat_connects_the_customer_and_the_staff_member_in_it(pool: PgPool) {
        let (owner, staff, bystander, customer) = (
            user(&pool, 1).await,
            user(&pool, 2).await,
            user(&pool, 3).await,
            user(&pool, 4).await,
        );
        let shop = store(&pool, owner).await;
        // the customer chats with one staff member of the store
        conversation(&pool, "direct", Some(shop), &[customer, staff]).await;
        let rel = PgPresenceRelations::new(pool);
        assert!(rel.share_conversation(customer, staff).await.unwrap());
        // the owner and a bystander are not in that chat, so neither is connected
        assert!(!rel.share_conversation(customer, owner).await.unwrap());
        assert!(!rel.share_conversation(customer, bystander).await.unwrap());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn group_membership_alone_does_not_connect_two_users(pool: PgPool) {
        let (a, b) = (user(&pool, 1).await, user(&pool, 2).await);
        conversation(&pool, "group", None, &[a, b]).await;
        let rel = PgPresenceRelations::new(pool);
        assert!(!rel.share_conversation(a, b).await.unwrap());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn sharing_is_on_unless_the_user_turned_it_off(pool: PgPool) {
        let (a, b) = (user(&pool, 1).await, user(&pool, 2).await);
        sqlx::query(
            "INSERT INTO user_presence_settings (user_id, share_presence, updated_at) \
             VALUES ($1, false, now())",
        )
        .bind(b.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
        let rel = PgPresenceRelations::new(pool);
        assert!(rel.shares_presence(a).await.unwrap());
        assert!(!rel.shares_presence(b).await.unwrap());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_block_in_either_direction_counts_and_only_between_that_pair(pool: PgPool) {
        let (a, b, c) = (
            user(&pool, 1).await,
            user(&pool, 2).await,
            user(&pool, 3).await,
        );
        sqlx::query(
            "INSERT INTO user_blocks (blocker_id, blocked_id, created_at) VALUES ($1, $2, now())",
        )
        .bind(a.as_uuid())
        .bind(b.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
        let rel = PgPresenceRelations::new(pool);
        assert!(rel.blocked_either_way(a, b).await.unwrap());
        assert!(rel.blocked_either_way(b, a).await.unwrap());
        assert!(!rel.blocked_either_way(a, c).await.unwrap());
    }
}

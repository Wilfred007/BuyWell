//! `PgContactCircleRepository`: the Postgres adapter for contact circles and
//! their membership.

use async_trait::async_trait;
use kudicall_common::{CircleId, UserId};
use kudicall_domain::contacts::{
    CircleMembership, CircleName, CircleRole, CircleType, ContactCircle, ContactCircleRepository,
};
use kudicall_domain::error::DomainError;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`ContactCircleRepository`].
pub struct PgContactCircleRepository {
    pool: PgPool,
}

impl PgContactCircleRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

fn parse_circle_type(raw: &str) -> Result<CircleType, DomainError> {
    CircleType::parse(raw)
        .ok_or_else(|| DomainError::Storage("unknown stored circle_type".to_string()))
}

fn parse_circle_role(raw: &str) -> Result<CircleRole, DomainError> {
    CircleRole::parse(raw)
        .ok_or_else(|| DomainError::Storage("unknown stored circle role".to_string()))
}

fn parse_circle_name(raw: &str) -> Result<CircleName, DomainError> {
    CircleName::parse(raw)
        .map_err(|_| DomainError::Storage("stored circle name failed to parse".to_string()))
}

#[async_trait]
impl ContactCircleRepository for PgContactCircleRepository {
    async fn create(
        &self,
        circle: &ContactCircle,
        creator_membership: &CircleMembership,
    ) -> Result<(), DomainError> {
        let mut tx = self.pool.begin().await.map_err(map_sqlx)?;

        sqlx::query!(
            r#"
            INSERT INTO contact_circles (id, creator_id, name, description, circle_type, is_private, max_members, created_at, updated_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            "#,
            circle.id.as_uuid(),
            circle.creator_id.as_uuid(),
            circle.name.as_str(),
            circle.description,
            circle.circle_type.as_str(),
            circle.is_private,
            circle.max_members,
            circle.created_at,
            circle.updated_at,
        )
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        sqlx::query!(
            r#"
            INSERT INTO contact_circle_members (circle_id, member_id, role, added_by, joined_at)
            VALUES ($1, $2, $3, $4, $5)
            "#,
            creator_membership.circle_id.as_uuid(),
            creator_membership.member_id.as_uuid(),
            creator_membership.role.as_str(),
            creator_membership.added_by.as_uuid(),
            creator_membership.joined_at,
        )
        .execute(&mut *tx)
        .await
        .map_err(map_sqlx)?;

        tx.commit().await.map_err(map_sqlx)?;
        Ok(())
    }

    async fn find_by_id(&self, id: CircleId) -> Result<Option<ContactCircle>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, creator_id, name, description, circle_type, is_private, max_members, created_at, updated_at
            FROM contact_circles
            WHERE id = $1
            "#,
            id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        let Some(row) = row else { return Ok(None) };
        Ok(Some(ContactCircle {
            id,
            creator_id: UserId::from_uuid(row.creator_id),
            name: parse_circle_name(&row.name)?,
            description: row.description,
            circle_type: parse_circle_type(&row.circle_type)?,
            is_private: row.is_private,
            max_members: row.max_members,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }))
    }

    async fn list_for_user(&self, user_id: UserId) -> Result<Vec<ContactCircle>, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT c.id, c.creator_id, c.name, c.description,
                   c.circle_type, c.is_private, c.max_members, c.created_at, c.updated_at
            FROM contact_circles c
            JOIN contact_circle_members m ON m.circle_id = c.id
            WHERE m.member_id = $1
            ORDER BY c.created_at
            "#,
            user_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        rows.into_iter()
            .map(|row| {
                Ok(ContactCircle {
                    id: CircleId::from_uuid(row.id),
                    creator_id: UserId::from_uuid(row.creator_id),
                    name: parse_circle_name(&row.name)?,
                    description: row.description,
                    circle_type: parse_circle_type(&row.circle_type)?,
                    is_private: row.is_private,
                    max_members: row.max_members,
                    created_at: row.created_at,
                    updated_at: row.updated_at,
                })
            })
            .collect()
    }

    async fn find_membership(
        &self,
        circle_id: CircleId,
        user_id: UserId,
    ) -> Result<Option<CircleMembership>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT role, added_by, joined_at
            FROM contact_circle_members
            WHERE circle_id = $1 AND member_id = $2
            "#,
            circle_id.as_uuid(),
            user_id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        let Some(row) = row else { return Ok(None) };
        Ok(Some(CircleMembership {
            circle_id,
            member_id: user_id,
            role: parse_circle_role(&row.role)?,
            added_by: UserId::from_uuid(row.added_by),
            joined_at: row.joined_at,
        }))
    }

    async fn list_members(
        &self,
        circle_id: CircleId,
    ) -> Result<Vec<CircleMembership>, DomainError> {
        let rows = sqlx::query!(
            r#"
            SELECT member_id, role, added_by, joined_at
            FROM contact_circle_members
            WHERE circle_id = $1
            ORDER BY joined_at
            "#,
            circle_id.as_uuid(),
        )
        .fetch_all(&self.pool)
        .await
        .map_err(map_sqlx)?;

        rows.into_iter()
            .map(|row| {
                Ok(CircleMembership {
                    circle_id,
                    member_id: UserId::from_uuid(row.member_id),
                    role: parse_circle_role(&row.role)?,
                    added_by: UserId::from_uuid(row.added_by),
                    joined_at: row.joined_at,
                })
            })
            .collect()
    }

    async fn member_count(&self, circle_id: CircleId) -> Result<i64, DomainError> {
        let row = sqlx::query!(
            r#"SELECT COUNT(*) AS "count!" FROM contact_circle_members WHERE circle_id = $1"#,
            circle_id.as_uuid(),
        )
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(row.count)
    }

    async fn add_member(&self, membership: &CircleMembership) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO contact_circle_members (circle_id, member_id, role, added_by, joined_at)
            VALUES ($1, $2, $3, $4, $5)
            "#,
            membership.circle_id.as_uuid(),
            membership.member_id.as_uuid(),
            membership.role.as_str(),
            membership.added_by.as_uuid(),
            membership.joined_at,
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
    use chrono::{TimeZone, Utc};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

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

    fn a_circle(id: CircleId, creator_id: UserId, max_members: i32) -> ContactCircle {
        ContactCircle::create(
            id,
            creator_id,
            CircleName::parse("Test circle").unwrap(),
            Some("desc".to_string()),
            CircleType::Family,
            true,
            Some(max_members),
            t0(),
        )
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn create_persists_the_circle_and_the_founding_membership(pool: PgPool) {
        let creator_id = UserId::generate();
        insert_user(&pool, creator_id, "+2348012340010").await;
        let repo = PgContactCircleRepository::new(pool);
        let circle_id = CircleId::generate();
        let circle = a_circle(circle_id, creator_id, 1000);
        let membership =
            CircleMembership::new(circle_id, creator_id, CircleRole::Admin, creator_id, t0());

        repo.create(&circle, &membership).await.unwrap();

        let found = repo.find_by_id(circle_id).await.unwrap().unwrap();
        assert_eq!(found.name.as_str(), "Test circle");
        assert_eq!(found.circle_type, CircleType::Family);

        let members = repo.list_members(circle_id).await.unwrap();
        assert_eq!(members.len(), 1);
        assert_eq!(members[0].member_id, creator_id);
        assert_eq!(members[0].role, CircleRole::Admin);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_by_id_returns_none_for_an_unknown_circle(pool: PgPool) {
        let repo = PgContactCircleRepository::new(pool);
        assert!(repo
            .find_by_id(CircleId::generate())
            .await
            .unwrap()
            .is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn list_for_user_returns_only_circles_the_user_belongs_to(pool: PgPool) {
        let creator_id = UserId::generate();
        let other_id = UserId::generate();
        insert_user(&pool, creator_id, "+2348012340011").await;
        insert_user(&pool, other_id, "+2348012340012").await;
        let repo = PgContactCircleRepository::new(pool);

        let mine_id = CircleId::generate();
        let mine = a_circle(mine_id, creator_id, 1000);
        repo.create(
            &mine,
            &CircleMembership::new(mine_id, creator_id, CircleRole::Admin, creator_id, t0()),
        )
        .await
        .unwrap();

        let not_mine_id = CircleId::generate();
        let not_mine = a_circle(not_mine_id, other_id, 1000);
        repo.create(
            &not_mine,
            &CircleMembership::new(not_mine_id, other_id, CircleRole::Admin, other_id, t0()),
        )
        .await
        .unwrap();

        let circles = repo.list_for_user(creator_id).await.unwrap();
        assert_eq!(circles.len(), 1);
        assert_eq!(circles[0].id, mine_id);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn member_count_reflects_added_members(pool: PgPool) {
        let creator_id = UserId::generate();
        let second_id = UserId::generate();
        insert_user(&pool, creator_id, "+2348012340013").await;
        insert_user(&pool, second_id, "+2348012340014").await;
        let repo = PgContactCircleRepository::new(pool);

        let circle_id = CircleId::generate();
        let circle = a_circle(circle_id, creator_id, 1000);
        repo.create(
            &circle,
            &CircleMembership::new(circle_id, creator_id, CircleRole::Admin, creator_id, t0()),
        )
        .await
        .unwrap();
        assert_eq!(repo.member_count(circle_id).await.unwrap(), 1);

        repo.add_member(&CircleMembership::new(
            circle_id,
            second_id,
            CircleRole::Member,
            creator_id,
            t0(),
        ))
        .await
        .unwrap();
        assert_eq!(repo.member_count(circle_id).await.unwrap(), 2);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_membership_returns_none_for_a_non_member(pool: PgPool) {
        let creator_id = UserId::generate();
        insert_user(&pool, creator_id, "+2348012340015").await;
        let repo = PgContactCircleRepository::new(pool);
        let circle_id = CircleId::generate();
        let circle = a_circle(circle_id, creator_id, 1000);
        repo.create(
            &circle,
            &CircleMembership::new(circle_id, creator_id, CircleRole::Admin, creator_id, t0()),
        )
        .await
        .unwrap();

        assert!(repo
            .find_membership(circle_id, UserId::generate())
            .await
            .unwrap()
            .is_none());
    }
}

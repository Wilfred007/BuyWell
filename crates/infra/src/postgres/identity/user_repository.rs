//! `PgUserRepository`: the Postgres adapter for the non-transactional user
//! profile read/write. The transactional auth path (registration, refresh)
//! uses `PgIdentityUnitOfWork` instead — see the port's own doc comment for
//! why this split exists.

use async_trait::async_trait;
use kudicall_common::UserId;
use kudicall_domain::error::DomainError;
use kudicall_domain::identity::{
    Email, PhoneNumber, Profile, Url, User, UserRepository, UserRole, UserStatus,
};
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`UserRepository`].
pub struct PgUserRepository {
    pool: PgPool,
}

impl PgUserRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl UserRepository for PgUserRepository {
    async fn find_by_id(&self, id: UserId) -> Result<Option<User>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, phone_number, phone_verified, status, role,
                   first_name, last_name, email, country, state, city, website,
                   date_of_birth, profile_image_id, created_at, updated_at
            FROM users
            WHERE id = $1
            "#,
            id.as_uuid(),
        )
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        let Some(row) = row else {
            return Ok(None);
        };

        let phone = PhoneNumber::parse(&row.phone_number)
            .map_err(|_| DomainError::Storage("stored phone_number failed to parse".to_string()))?;
        let status = UserStatus::parse(&row.status)
            .ok_or_else(|| DomainError::Storage("unknown stored user status".to_string()))?;
        let role = UserRole::parse(&row.role)
            .ok_or_else(|| DomainError::Storage("unknown stored user role".to_string()))?;
        let email = row
            .email
            .map(|e| Email::parse(&e))
            .transpose()
            .map_err(|_| DomainError::Storage("stored email failed to parse".to_string()))?;
        let website = row
            .website
            .map(|w| Url::parse(&w))
            .transpose()
            .map_err(|_| DomainError::Storage("stored website failed to parse".to_string()))?;

        Ok(Some(User {
            id,
            phone,
            phone_verified: row.phone_verified,
            status,
            role,
            created_at: row.created_at,
            updated_at: row.updated_at,
            profile: Profile {
                first_name: row.first_name,
                last_name: row.last_name,
                email,
                country: row.country,
                state: row.state,
                city: row.city,
                website,
                date_of_birth: row.date_of_birth,
                profile_image_id: row.profile_image_id,
            },
        }))
    }

    async fn save_profile(&self, id: UserId, profile: &Profile) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            UPDATE users
            SET first_name = $2, last_name = $3, email = $4, country = $5,
                state = $6, city = $7, website = $8, date_of_birth = $9,
                profile_image_id = $10, updated_at = now()
            WHERE id = $1
            "#,
            id.as_uuid(),
            profile.first_name,
            profile.last_name,
            profile.email.as_ref().map(Email::as_str),
            profile.country,
            profile.state,
            profile.city,
            profile.website.as_ref().map(Url::as_str),
            profile.date_of_birth,
            profile.profile_image_id,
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
    use chrono::NaiveDate;

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_by_id_returns_none_for_an_unknown_id(pool: PgPool) {
        let repo = PgUserRepository::new(pool);
        let found = repo.find_by_id(UserId::generate()).await.unwrap();
        assert!(found.is_none());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn a_freshly_inserted_user_has_an_all_null_profile(pool: PgPool) {
        let id = UserId::generate();
        sqlx::query!(
            "INSERT INTO users (id, phone_number) VALUES ($1, $2)",
            id.as_uuid(),
            "+2348012340000",
        )
        .execute(&pool)
        .await
        .unwrap();

        let repo = PgUserRepository::new(pool);
        let user = repo.find_by_id(id).await.unwrap().unwrap();
        assert_eq!(user.profile, Profile::default());
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn save_profile_then_find_by_id_round_trips_every_field(pool: PgPool) {
        let id = UserId::generate();
        sqlx::query!(
            "INSERT INTO users (id, phone_number) VALUES ($1, $2)",
            id.as_uuid(),
            "+2348012340001",
        )
        .execute(&pool)
        .await
        .unwrap();

        let repo = PgUserRepository::new(pool);
        let profile = Profile {
            first_name: Some("Ada".to_string()),
            last_name: Some("Lovelace".to_string()),
            email: Some(Email::parse("ada@example.com").unwrap()),
            country: Some("Nigeria".to_string()),
            state: Some("Lagos".to_string()),
            city: Some("Ikeja".to_string()),
            website: Some(Url::parse("https://example.com").unwrap()),
            date_of_birth: Some(NaiveDate::from_ymd_opt(1995, 6, 15).unwrap()),
            profile_image_id: Some("img_123".to_string()),
        };
        repo.save_profile(id, &profile).await.unwrap();

        let user = repo.find_by_id(id).await.unwrap().unwrap();
        assert_eq!(user.profile, profile);
    }
}

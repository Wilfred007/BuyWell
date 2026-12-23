//! `PgAdminOtpChallengeRepository`: the Postgres adapter for the
//! non-transactional admin second-factor OTP write (issued in step 1 of admin
//! login). The verify path loads the latest challenge under a row lock via the
//! admin unit-of-work instead.

use async_trait::async_trait;
use kudicall_domain::error::DomainError;
use kudicall_domain::identity::{AdminOtpChallenge, AdminOtpChallengeRepository};
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`AdminOtpChallengeRepository`].
pub struct PgAdminOtpChallengeRepository {
    pool: PgPool,
}

impl PgAdminOtpChallengeRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl AdminOtpChallengeRepository for PgAdminOtpChallengeRepository {
    async fn insert(&self, challenge: &AdminOtpChallenge) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO admin_otp_challenges
                (id, admin_id, code_hash, expires_at,
                 attempts, max_attempts, consumed_at, created_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
            "#,
            challenge.id.as_uuid(),
            challenge.admin_id.as_uuid(),
            challenge.code_hash.as_bytes(),
            challenge.expires_at,
            challenge.attempts,
            challenge.max_attempts,
            challenge.consumed_at,
            challenge.created_at,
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
    use crate::postgres::identity::PgAdminRepository;
    use chrono::{Duration, Utc};
    use kudicall_common::{AdminId, OtpChallengeId};
    use kudicall_domain::identity::{
        Admin, AdminRepository, AdminRole, Email, OtpCodeHash, PasswordHash,
    };

    async fn seed_admin(pool: &PgPool) -> AdminId {
        let admin = Admin::register(
            AdminId::generate(),
            Email::parse("admin@kudicall.com").unwrap(),
            PasswordHash::new("$argon2id$v=19$stub".to_string()),
            AdminRole::SuperAdmin,
            Utc::now(),
        );
        PgAdminRepository::new(pool.clone())
            .insert(&admin)
            .await
            .unwrap();
        admin.id
    }

    fn challenge(admin_id: AdminId) -> AdminOtpChallenge {
        AdminOtpChallenge::new(
            OtpChallengeId::generate(),
            admin_id,
            OtpCodeHash::new(vec![7; 32]),
            Utc::now(),
            Duration::minutes(10),
            5,
        )
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn insert_persists_an_admin_challenge(pool: PgPool) {
        let admin_id = seed_admin(&pool).await;
        let repo = PgAdminOtpChallengeRepository::new(pool.clone());
        repo.insert(&challenge(admin_id)).await.unwrap();

        let count = sqlx::query_scalar!(
            r#"SELECT COUNT(*) AS "c!" FROM admin_otp_challenges WHERE admin_id = $1"#,
            admin_id.as_uuid(),
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(count, 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn insert_for_an_unknown_admin_is_a_storage_error(pool: PgPool) {
        // No admin row → the admin_id FK rejects the challenge; the sqlx error
        // must be mapped opaquely, never escape as a SQLSTATE.
        let repo = PgAdminOtpChallengeRepository::new(pool);
        let err = repo
            .insert(&challenge(AdminId::generate()))
            .await
            .unwrap_err();
        assert!(matches!(err, DomainError::Storage(_)));
    }
}

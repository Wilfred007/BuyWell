//! PostgreSQL implementation of the KYC repository port.

use async_trait::async_trait;
use kudicall_common::UserId;
use kudicall_domain::error::DomainError;
use kudicall_domain::kyc::{KycRepository, KycStatus, KycVerification};
use serde_json::json;
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed KYC repository.
pub struct PgKycRepository {
    pool: PgPool,
}

impl PgKycRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl KycRepository for PgKycRepository {
    async fn find_bvn_status(&self, user_id: UserId) -> Result<Option<KycStatus>, DomainError> {
        let status = sqlx::query_scalar::<_, String>(
            "SELECT status::text FROM kyc_verifications WHERE user_id = $1 AND identifier_type = 'BVN'",
        )
        .bind(user_id.as_uuid())
        .fetch_optional(&self.pool)
        .await
        .map_err(map_sqlx)?;

        status
            .map(|value| {
                KycStatus::parse(&value)
                    .ok_or_else(|| DomainError::Storage("unknown stored KYC status".to_string()))
            })
            .transpose()
    }

    async fn upsert_bvn(&self, verification: &KycVerification) -> Result<(), DomainError> {
        let verification_data = match verification.identity.as_ref() {
            Some(identity) => json!({
                "first_name": identity.first_name,
                "middle_name": identity.middle_name,
                "last_name": identity.last_name,
                "dob": identity.date_of_birth,
                "mobile": identity.mobile,
                "formatted_dob": identity.formatted_date_of_birth,
                "is_blacklisted": identity.is_blacklisted,
            }),
            None => json!({ "verified": false }),
        };

        let mut transaction = self.pool.begin().await.map_err(map_sqlx)?;
        sqlx::query(
            r#"
            INSERT INTO kyc_verifications (
                id, user_id, identifier_type, identifier_hash, status,
                verification_data, verified_at, created_at, updated_at
            )
            VALUES ($1, $2, 'BVN', $3, $4::kyc_status, $5, $6, $7, $8)
            ON CONFLICT (user_id, identifier_type) DO UPDATE SET
                identifier_hash = EXCLUDED.identifier_hash,
                status = EXCLUDED.status,
                verification_data = EXCLUDED.verification_data,
                verified_at = EXCLUDED.verified_at,
                updated_at = EXCLUDED.updated_at
            "#,
        )
        .bind(verification.id)
        .bind(verification.user_id.as_uuid())
        .bind(&verification.identifier_hash)
        .bind(verification.status.as_str())
        .bind(verification_data)
        .bind(verification.verified_at)
        .bind(verification.created_at)
        .bind(verification.updated_at)
        .execute(&mut *transaction)
        .await
        .map_err(map_sqlx)?;

        if verification.status == KycStatus::Verified {
            sqlx::query("UPDATE users SET kyc_identifier_hash = $1, updated_at = $2 WHERE id = $3")
                .bind(&verification.identifier_hash)
                .bind(verification.updated_at)
                .bind(verification.user_id.as_uuid())
                .execute(&mut *transaction)
                .await
                .map_err(map_sqlx)?;
        }

        transaction.commit().await.map_err(map_sqlx)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, Utc};
    use kudicall_domain::kyc::BvnIdentity;

    use super::*;

    async fn insert_user(pool: &PgPool, user_id: UserId) {
        sqlx::query("INSERT INTO users (id, phone_number) VALUES ($1, $2)")
            .bind(user_id.as_uuid())
            .bind(format!(
                "+234{}",
                user_id.as_uuid().as_u128() % 10_000_000_000_u128
            ))
            .execute(pool)
            .await
            .expect("test user insert succeeds");
    }

    fn verification(user_id: UserId, status: KycStatus) -> KycVerification {
        let now = DateTime::<Utc>::from_timestamp(1_700_000_000, 0).expect("valid test timestamp");
        let verified = status == KycStatus::Verified;
        KycVerification {
            id: uuid::Uuid::new_v4(),
            user_id,
            identifier_hash: verified.then(|| "argon2-audit-hash".to_string()),
            status,
            identity: verified.then(|| BvnIdentity {
                first_name: "Ada".to_string(),
                middle_name: None,
                last_name: "Okafor".to_string(),
                date_of_birth: "1990-01-01".to_string(),
                mobile: "+2348012345678".to_string(),
                formatted_date_of_birth: "01-Jan-1990".to_string(),
                is_blacklisted: "NO".to_string(),
            }),
            verified_at: verified.then_some(now),
            created_at: now,
            updated_at: now,
        }
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn verified_upsert_sets_status_and_user_hash_atomically(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id).await;
        let repository = PgKycRepository::new(pool.clone());

        repository
            .upsert_bvn(&verification(user_id, KycStatus::Verified))
            .await
            .expect("verified record persists");

        assert_eq!(
            repository
                .find_bvn_status(user_id)
                .await
                .expect("status read succeeds"),
            Some(KycStatus::Verified)
        );
        let hash = sqlx::query_scalar::<_, Option<String>>(
            "SELECT kyc_identifier_hash FROM users WHERE id = $1",
        )
        .bind(user_id.as_uuid())
        .fetch_one(&pool)
        .await
        .expect("user hash read succeeds");
        assert_eq!(hash.as_deref(), Some("argon2-audit-hash"));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn failed_attempt_upserts_without_setting_a_user_hash(pool: PgPool) {
        let user_id = UserId::generate();
        insert_user(&pool, user_id).await;
        let repository = PgKycRepository::new(pool.clone());

        repository
            .upsert_bvn(&verification(user_id, KycStatus::Failed))
            .await
            .expect("failed attempt persists");

        assert_eq!(
            repository
                .find_bvn_status(user_id)
                .await
                .expect("status read succeeds"),
            Some(KycStatus::Failed)
        );
        let hash = sqlx::query_scalar::<_, Option<String>>(
            "SELECT kyc_identifier_hash FROM users WHERE id = $1",
        )
        .bind(user_id.as_uuid())
        .fetch_one(&pool)
        .await
        .expect("user hash read succeeds");
        assert!(hash.is_none());
    }
}

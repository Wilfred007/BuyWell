//! `PgOtpChallengeRepository`: the Postgres adapter for the non-transactional
//! challenge writes and the rate-limit count.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_domain::error::DomainError;
use kudicall_domain::identity::{OtpChallenge, OtpChallengeRepository, PhoneNumber};
use sqlx::PgPool;

use crate::postgres::map_sqlx;

/// Postgres-backed [`OtpChallengeRepository`].
pub struct PgOtpChallengeRepository {
    pool: PgPool,
}

impl PgOtpChallengeRepository {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl OtpChallengeRepository for PgOtpChallengeRepository {
    async fn insert(&self, challenge: &OtpChallenge) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO otp_challenges
                (id, phone_number, code_hash, purpose, expires_at,
                 attempts, max_attempts, consumed_at, created_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            "#,
            challenge.id.as_uuid(),
            challenge.phone.as_str(),
            challenge.code_hash.as_bytes(),
            challenge.purpose.as_str(),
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

    async fn count_recent_for_phone(
        &self,
        phone: &PhoneNumber,
        since: DateTime<Utc>,
    ) -> Result<i64, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT COUNT(*) AS "count!"
            FROM otp_challenges
            WHERE phone_number = $1 AND created_at >= $2
            "#,
            phone.as_str(),
            since,
        )
        .fetch_one(&self.pool)
        .await
        .map_err(map_sqlx)?;
        Ok(row.count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use kudicall_common::OtpChallengeId;
    use kudicall_domain::identity::{OtpChallenge, OtpCodeHash, OtpPurpose};

    fn challenge(phone: &str, created_at: DateTime<Utc>) -> OtpChallenge {
        OtpChallenge::new(
            OtpChallengeId::generate(),
            PhoneNumber::parse(phone).unwrap(),
            OtpCodeHash::new(vec![7; 32]),
            OtpPurpose::UserAuth,
            created_at,
            Duration::minutes(5),
            5,
        )
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn insert_then_count_recent(pool: PgPool) {
        let repo = PgOtpChallengeRepository::new(pool);
        let now = Utc::now();
        repo.insert(&challenge("+2348012345678", now))
            .await
            .unwrap();
        repo.insert(&challenge("+2348012345678", now - Duration::hours(2)))
            .await
            .unwrap();

        let phone = PhoneNumber::parse("+2348012345678").unwrap();
        // only the recent one is within the last hour
        let recent = repo
            .count_recent_for_phone(&phone, now - Duration::hours(1))
            .await
            .unwrap();
        assert_eq!(recent, 1);
        // both are within the last three hours
        let all = repo
            .count_recent_for_phone(&phone, now - Duration::hours(3))
            .await
            .unwrap();
        assert_eq!(all, 2);
        // a different phone has none
        let other = repo
            .count_recent_for_phone(
                &PhoneNumber::parse("+2349099999999").unwrap(),
                now - Duration::hours(3),
            )
            .await
            .unwrap();
        assert_eq!(other, 0);
    }
}

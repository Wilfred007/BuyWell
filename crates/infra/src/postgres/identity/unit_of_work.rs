//! `PgIdentityUnitOfWork` / `PgIdentityTx`: the Postgres implementation of the
//! identity transaction. `PgIdentityTx` owns a `sqlx::Transaction`; the app sees
//! only domain-typed methods, so `sqlx` never leaks upward (§4.1). The verify
//! path loads the challenge `FOR UPDATE`, so two concurrent verifies serialise.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{OtpChallengeId, RefreshTokenId, SessionId, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::identity::{
    IdentityTx, IdentityUnitOfWork, OtpChallenge, OtpCodeHash, OtpPurpose, PhoneNumber, Profile,
    RefreshTokenHash, RefreshTokenRecord, Session, SessionRevocationReason, User, UserRole,
    UserStatus,
};
use sqlx::{PgPool, Postgres, Transaction};

use crate::postgres::map_sqlx;

/// Postgres-backed [`IdentityUnitOfWork`].
pub struct PgIdentityUnitOfWork {
    pool: PgPool,
}

impl PgIdentityUnitOfWork {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl IdentityUnitOfWork for PgIdentityUnitOfWork {
    async fn begin(&self) -> Result<Box<dyn IdentityTx>, DomainError> {
        let tx = self.pool.begin().await.map_err(map_sqlx)?;
        Ok(Box::new(PgIdentityTx { tx }))
    }
}

/// A live Postgres identity transaction.
pub struct PgIdentityTx {
    tx: Transaction<'static, Postgres>,
}

#[async_trait]
impl IdentityTx for PgIdentityTx {
    async fn find_challenge_for_update(
        &mut self,
        id: OtpChallengeId,
    ) -> Result<Option<OtpChallenge>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, phone_number, code_hash, purpose, expires_at,
                   attempts, max_attempts, consumed_at, created_at
            FROM otp_challenges
            WHERE id = $1
            FOR UPDATE
            "#,
            id.as_uuid(),
        )
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        let Some(row) = row else {
            return Ok(None);
        };
        let purpose = OtpPurpose::parse(&row.purpose)
            .ok_or_else(|| DomainError::Storage(format!("unknown otp purpose: {}", row.purpose)))?;
        let phone = PhoneNumber::parse(&row.phone_number)
            .map_err(|_| DomainError::Storage("invalid phone in otp_challenges".to_string()))?;
        Ok(Some(OtpChallenge {
            id: OtpChallengeId::from_uuid(row.id),
            phone,
            code_hash: OtpCodeHash::new(row.code_hash),
            purpose,
            expires_at: row.expires_at,
            attempts: row.attempts,
            max_attempts: row.max_attempts,
            consumed_at: row.consumed_at,
            created_at: row.created_at,
        }))
    }

    async fn save_challenge(&mut self, challenge: &OtpChallenge) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            UPDATE otp_challenges
            SET attempts = $2, consumed_at = $3
            WHERE id = $1
            "#,
            challenge.id.as_uuid(),
            challenge.attempts,
            challenge.consumed_at,
        )
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn find_user_by_phone(
        &mut self,
        phone: &PhoneNumber,
    ) -> Result<Option<User>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, phone_number, phone_verified, status, role, created_at, updated_at
            FROM users
            WHERE phone_number = $1
            "#,
            phone.as_str(),
        )
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        let Some(row) = row else {
            return Ok(None);
        };
        let status = UserStatus::parse(&row.status)
            .ok_or_else(|| DomainError::Storage(format!("unknown user status: {}", row.status)))?;
        let role = UserRole::parse(&row.role)
            .ok_or_else(|| DomainError::Storage(format!("unknown user role: {}", row.role)))?;
        let phone = PhoneNumber::parse(&row.phone_number)
            .map_err(|_| DomainError::Storage("invalid phone in users".to_string()))?;
        Ok(Some(User {
            id: UserId::from_uuid(row.id),
            phone,
            phone_verified: row.phone_verified,
            status,
            role,
            created_at: row.created_at,
            updated_at: row.updated_at,
            // The auth/session path never needs profile data — it's read via
            // the separate `UserRepository` port (P15-09). Defaulting here
            // avoids fetching columns this query has no use for.
            profile: Profile::default(),
        }))
    }

    async fn create_user(&mut self, user: &User) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO users
                (id, phone_number, phone_verified, status, role, created_at, updated_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            "#,
            user.id.as_uuid(),
            user.phone.as_str(),
            user.phone_verified,
            user.status.as_str(),
            user.role.as_str(),
            user.created_at,
            user.updated_at,
        )
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn find_user_by_id(&mut self, id: UserId) -> Result<Option<User>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, phone_number, phone_verified, status, role, created_at, updated_at
            FROM users
            WHERE id = $1
            "#,
            id.as_uuid(),
        )
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        let Some(row) = row else {
            return Ok(None);
        };
        let status = UserStatus::parse(&row.status)
            .ok_or_else(|| DomainError::Storage(format!("unknown user status: {}", row.status)))?;
        let role = UserRole::parse(&row.role)
            .ok_or_else(|| DomainError::Storage(format!("unknown user role: {}", row.role)))?;
        let phone = PhoneNumber::parse(&row.phone_number)
            .map_err(|_| DomainError::Storage("invalid phone in users".to_string()))?;
        Ok(Some(User {
            id: UserId::from_uuid(row.id),
            phone,
            phone_verified: row.phone_verified,
            status,
            role,
            created_at: row.created_at,
            updated_at: row.updated_at,
            // The auth/session path never needs profile data — it's read via
            // the separate `UserRepository` port (P15-09). Defaulting here
            // avoids fetching columns this query has no use for.
            profile: Profile::default(),
        }))
    }

    async fn create_session(&mut self, session: &Session) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO sessions
                (id, user_id, created_at, last_used_at, absolute_expires_at,
                 revoked_at, revoked_reason, user_agent, ip)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            "#,
            session.id.as_uuid(),
            session.user_id.as_uuid(),
            session.created_at,
            session.last_used_at,
            session.absolute_expires_at,
            session.revoked_at,
            session.revoked_reason.map(|r| r.as_str()),
            session.user_agent.as_deref(),
            session.ip.as_deref(),
        )
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn insert_refresh_token(
        &mut self,
        token: &RefreshTokenRecord,
    ) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO refresh_tokens
                (id, session_id, token_hash, created_at, expires_at, consumed_at, replaced_by)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            "#,
            token.id.as_uuid(),
            token.session_id.as_uuid(),
            token.token_hash.as_bytes(),
            token.created_at,
            token.expires_at,
            token.consumed_at,
            token.replaced_by.map(|r| r.as_uuid()),
        )
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn find_refresh_token_by_hash_for_update(
        &mut self,
        hash: &RefreshTokenHash,
    ) -> Result<Option<RefreshTokenRecord>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, session_id, token_hash, created_at, expires_at, consumed_at, replaced_by
            FROM refresh_tokens
            WHERE token_hash = $1
            FOR UPDATE
            "#,
            hash.as_bytes(),
        )
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        let Some(row) = row else {
            return Ok(None);
        };
        Ok(Some(RefreshTokenRecord {
            id: RefreshTokenId::from_uuid(row.id),
            session_id: SessionId::from_uuid(row.session_id),
            token_hash: RefreshTokenHash::new(row.token_hash),
            created_at: row.created_at,
            expires_at: row.expires_at,
            consumed_at: row.consumed_at,
            replaced_by: row.replaced_by.map(RefreshTokenId::from_uuid),
        }))
    }

    async fn find_session_for_update(
        &mut self,
        id: SessionId,
    ) -> Result<Option<Session>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, user_id, created_at, last_used_at, absolute_expires_at,
                   revoked_at, revoked_reason, user_agent, ip
            FROM sessions
            WHERE id = $1
            FOR UPDATE
            "#,
            id.as_uuid(),
        )
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        let Some(row) = row else {
            return Ok(None);
        };
        let revoked_reason = match row.revoked_reason {
            Some(r) => Some(
                SessionRevocationReason::parse(&r)
                    .ok_or_else(|| DomainError::Storage(format!("unknown revoked_reason: {r}")))?,
            ),
            None => None,
        };
        Ok(Some(Session {
            id: SessionId::from_uuid(row.id),
            user_id: UserId::from_uuid(row.user_id),
            created_at: row.created_at,
            last_used_at: row.last_used_at,
            absolute_expires_at: row.absolute_expires_at,
            revoked_at: row.revoked_at,
            revoked_reason,
            user_agent: row.user_agent,
            ip: row.ip,
        }))
    }

    async fn consume_refresh_token(
        &mut self,
        token: &RefreshTokenRecord,
    ) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            UPDATE refresh_tokens
            SET consumed_at = $2, replaced_by = $3
            WHERE id = $1
            "#,
            token.id.as_uuid(),
            token.consumed_at,
            token.replaced_by.map(|r| r.as_uuid()),
        )
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn touch_session(
        &mut self,
        id: SessionId,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            UPDATE sessions
            SET last_used_at = $2
            WHERE id = $1
            "#,
            id.as_uuid(),
            now,
        )
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn revoke_session(
        &mut self,
        id: SessionId,
        reason: SessionRevocationReason,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        // First revocation wins: WHERE revoked_at IS NULL preserves the original
        // reason/time if the session is already revoked.
        sqlx::query!(
            r#"
            UPDATE sessions
            SET revoked_at = $2, revoked_reason = $3
            WHERE id = $1 AND revoked_at IS NULL
            "#,
            id.as_uuid(),
            now,
            reason.as_str(),
        )
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn revoke_all_sessions_for_user(
        &mut self,
        user_id: UserId,
        reason: SessionRevocationReason,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        // Lock the affected rows in id order so this bulk revoke
        // cannot deadlock against a concurrent single-session lock.
        sqlx::query!(
            r#"
            UPDATE sessions
            SET revoked_at = $2, revoked_reason = $3
            WHERE id IN (
                SELECT id FROM sessions
                WHERE user_id = $1 AND revoked_at IS NULL
                ORDER BY id
                FOR UPDATE
            )
            "#,
            user_id.as_uuid(),
            now,
            reason.as_str(),
        )
        .execute(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;
        Ok(())
    }

    async fn commit(self: Box<Self>) -> Result<(), DomainError> {
        let this = *self;
        this.tx.commit().await.map_err(map_sqlx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::postgres::identity::PgOtpChallengeRepository;
    use chrono::{Duration, Utc};
    use kudicall_domain::identity::{OtpChallengeRepository, OtpCodeHash, OtpPurpose};

    #[sqlx::test(migrations = "../../migrations")]
    async fn verify_flow_consumes_and_registers_atomically(pool: PgPool) {
        // seed a challenge via the repo
        let repo = PgOtpChallengeRepository::new(pool.clone());
        let now = Utc::now();
        let phone = PhoneNumber::parse("+2348012345678").unwrap();
        let mut challenge = OtpChallenge::new(
            OtpChallengeId::generate(),
            phone.clone(),
            OtpCodeHash::new(vec![1; 32]),
            OtpPurpose::UserAuth,
            now,
            Duration::minutes(5),
            5,
        );
        repo.insert(&challenge).await.unwrap();

        // run the atomic verify sequence in one transaction
        let uow = PgIdentityUnitOfWork::new(pool.clone());
        let mut tx = uow.begin().await.unwrap();
        let loaded = tx
            .find_challenge_for_update(challenge.id)
            .await
            .unwrap()
            .expect("challenge present");
        assert_eq!(loaded.attempts, 0);
        assert_eq!(loaded.phone, phone);

        challenge.consume(now);
        assert!(tx.find_user_by_phone(&phone).await.unwrap().is_none());
        let user = User::register(UserId::generate(), phone.clone(), now);
        tx.create_user(&user).await.unwrap();
        tx.save_challenge(&challenge).await.unwrap();
        tx.commit().await.unwrap();

        // after commit: challenge consumed, user persisted
        let mut tx2 = uow.begin().await.unwrap();
        let after = tx2
            .find_challenge_for_update(challenge.id)
            .await
            .unwrap()
            .unwrap();
        assert!(after.is_consumed());
        let found = tx2.find_user_by_phone(&phone).await.unwrap().unwrap();
        assert_eq!(found.id, user.id);
        assert!(found.phone_verified);
        tx2.commit().await.unwrap();
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn missing_challenge_is_none(pool: PgPool) {
        let uow = PgIdentityUnitOfWork::new(pool);
        let mut tx = uow.begin().await.unwrap();
        let out = tx
            .find_challenge_for_update(OtpChallengeId::generate())
            .await
            .unwrap();
        assert!(out.is_none());
        tx.commit().await.unwrap();
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn rotate_then_replay_reveals_reuse(pool: PgPool) {
        use kudicall_common::{RefreshTokenId, SessionId, UserId};
        use kudicall_domain::identity::{
            RefreshTokenHash, RefreshTokenRecord, Session, SessionRevocationReason, User,
        };

        let uow = PgIdentityUnitOfWork::new(pool.clone());
        let now = Utc::now();
        let phone = PhoneNumber::parse("+2348012345678").unwrap();

        // seed a user, a session, and one refresh token
        let user = User::register(UserId::generate(), phone.clone(), now);
        let session = Session::open(
            SessionId::generate(),
            user.id,
            now,
            Duration::days(90),
            None,
            None,
        );
        let token = RefreshTokenRecord::issue(
            RefreshTokenId::generate(),
            session.id,
            RefreshTokenHash::new(vec![1; 32]),
            now,
            Duration::days(30),
        );
        let mut tx = uow.begin().await.unwrap();
        tx.create_user(&user).await.unwrap();
        tx.create_session(&session).await.unwrap();
        tx.insert_refresh_token(&token).await.unwrap();
        tx.commit().await.unwrap();

        // rotate: insert the replacement, then consume the old (FK order)
        let next = RefreshTokenRecord::issue(
            RefreshTokenId::generate(),
            session.id,
            RefreshTokenHash::new(vec![2; 32]),
            now,
            Duration::days(30),
        );
        let mut tx = uow.begin().await.unwrap();
        let loaded = tx
            .find_refresh_token_by_hash_for_update(&RefreshTokenHash::new(vec![1; 32]))
            .await
            .unwrap()
            .expect("token present");
        assert!(!loaded.is_consumed());
        tx.insert_refresh_token(&next).await.unwrap();
        let mut consumed = loaded;
        consumed.consume(now, next.id);
        tx.consume_refresh_token(&consumed).await.unwrap();
        tx.touch_session(session.id, now).await.unwrap();
        tx.commit().await.unwrap();

        // the old token is now consumed (a replay would be caught by the app)
        let mut tx = uow.begin().await.unwrap();
        let old = tx
            .find_refresh_token_by_hash_for_update(&RefreshTokenHash::new(vec![1; 32]))
            .await
            .unwrap()
            .unwrap();
        assert!(old.is_consumed());
        assert_eq!(old.replaced_by, Some(next.id));

        // revoke the family (reuse response) and confirm the session is dead
        tx.revoke_session(session.id, SessionRevocationReason::ReuseDetected, now)
            .await
            .unwrap();
        tx.commit().await.unwrap();

        let mut tx = uow.begin().await.unwrap();
        let s = tx
            .find_session_for_update(session.id)
            .await
            .unwrap()
            .unwrap();
        assert!(s.is_revoked());
        assert_eq!(
            s.revoked_reason,
            Some(SessionRevocationReason::ReuseDetected)
        );
        tx.commit().await.unwrap();
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn logout_all_revokes_every_session_for_the_user(pool: PgPool) {
        use kudicall_common::{SessionId, UserId};
        use kudicall_domain::identity::{Session, SessionRevocationReason, User};

        let uow = PgIdentityUnitOfWork::new(pool.clone());
        let now = Utc::now();
        let user = User::register(
            UserId::generate(),
            PhoneNumber::parse("+2348012345678").unwrap(),
            now,
        );
        let s1 = Session::open(
            SessionId::generate(),
            user.id,
            now,
            Duration::days(90),
            None,
            None,
        );
        let s2 = Session::open(
            SessionId::generate(),
            user.id,
            now,
            Duration::days(90),
            None,
            None,
        );

        let mut tx = uow.begin().await.unwrap();
        tx.create_user(&user).await.unwrap();
        tx.create_session(&s1).await.unwrap();
        tx.create_session(&s2).await.unwrap();
        tx.revoke_all_sessions_for_user(user.id, SessionRevocationReason::LogoutAll, now)
            .await
            .unwrap();
        tx.commit().await.unwrap();

        let mut tx = uow.begin().await.unwrap();
        for id in [s1.id, s2.id] {
            let s = tx.find_session_for_update(id).await.unwrap().unwrap();
            assert!(s.is_revoked());
            assert_eq!(s.revoked_reason, Some(SessionRevocationReason::LogoutAll));
        }
        tx.commit().await.unwrap();
    }
}

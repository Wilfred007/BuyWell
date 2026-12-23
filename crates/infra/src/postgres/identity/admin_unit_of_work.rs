//! `PgAdminUnitOfWork` / `PgAdminTx`: the Postgres implementation of the admin
//! identity transaction, the parallel twin of [`PgIdentityUnitOfWork`]. Over one
//! `sqlx::Transaction`, `AdminVerifyOtp` locks the admin's latest challenge
//! (`FOR UPDATE`, so two concurrent verifies serialise), consumes it, opens an
//! admin session, and inserts the first refresh token. The app sees only
//! domain-typed methods, so `sqlx` never leaks upward (§4.1). The surface now
//! covers verify, rotation, and revocation.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{AdminId, OtpChallengeId, RefreshTokenId, SessionId};
use kudicall_domain::error::DomainError;
use kudicall_domain::identity::{
    Admin, AdminOtpChallenge, AdminRole, AdminSession, AdminStatus, AdminTx, AdminUnitOfWork,
    Email, OtpCodeHash, PasswordHash, RefreshTokenHash, RefreshTokenRecord,
    SessionRevocationReason,
};
use sqlx::{PgPool, Postgres, Transaction};

use crate::postgres::map_sqlx;

/// Postgres-backed [`AdminUnitOfWork`].
pub struct PgAdminUnitOfWork {
    pool: PgPool,
}

impl PgAdminUnitOfWork {
    /// Wrap a connection pool.
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }
}

#[async_trait]
impl AdminUnitOfWork for PgAdminUnitOfWork {
    async fn begin(&self) -> Result<Box<dyn AdminTx>, DomainError> {
        let tx = self.pool.begin().await.map_err(map_sqlx)?;
        Ok(Box::new(PgAdminTx { tx }))
    }
}

/// A live Postgres admin identity transaction.
pub struct PgAdminTx {
    tx: Transaction<'static, Postgres>,
}

#[async_trait]
impl AdminTx for PgAdminTx {
    async fn find_admin_by_email(&mut self, email: &Email) -> Result<Option<Admin>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, email, password_hash, role, status,
                   failed_attempts, locked_until, created_at, updated_at
            FROM admins
            WHERE email = $1
            "#,
            email.as_str(),
        )
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        let Some(row) = row else {
            return Ok(None);
        };
        let status = AdminStatus::parse(&row.status)
            .ok_or_else(|| DomainError::Storage(format!("unknown admin status: {}", row.status)))?;
        let role = AdminRole::parse(&row.role)
            .ok_or_else(|| DomainError::Storage(format!("unknown admin role: {}", row.role)))?;
        let email = Email::parse(&row.email)
            .map_err(|_| DomainError::Storage("invalid email in admins".to_string()))?;
        Ok(Some(Admin {
            id: AdminId::from_uuid(row.id),
            email,
            password_hash: PasswordHash::new(row.password_hash),
            role,
            status,
            failed_attempts: row.failed_attempts,
            locked_until: row.locked_until,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }))
    }

    async fn find_admin_by_id(&mut self, id: AdminId) -> Result<Option<Admin>, DomainError> {
        // No FOR UPDATE: the refresh path reads the admin for access-token
        // claims and does not write it. Taking a needless row lock here would
        // widen the contention window against the login path, which does write
        // failed_attempts/locked_until.
        let row = sqlx::query!(
            r#"
            SELECT id, email, password_hash, role, status,
                   failed_attempts, locked_until, created_at, updated_at
            FROM admins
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
        let status = AdminStatus::parse(&row.status)
            .ok_or_else(|| DomainError::Storage(format!("unknown admin status: {}", row.status)))?;
        let role = AdminRole::parse(&row.role)
            .ok_or_else(|| DomainError::Storage(format!("unknown admin role: {}", row.role)))?;
        let email = Email::parse(&row.email)
            .map_err(|_| DomainError::Storage("invalid email in admins".to_string()))?;
        Ok(Some(Admin {
            id: AdminId::from_uuid(row.id),
            email,
            password_hash: PasswordHash::new(row.password_hash),
            role,
            status,
            failed_attempts: row.failed_attempts,
            locked_until: row.locked_until,
            created_at: row.created_at,
            updated_at: row.updated_at,
        }))
    }

    async fn find_latest_admin_challenge_for_update(
        &mut self,
        admin_id: AdminId,
    ) -> Result<Option<AdminOtpChallenge>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, admin_id, code_hash, expires_at,
                   attempts, max_attempts, consumed_at, created_at
            FROM admin_otp_challenges
            WHERE admin_id = $1 AND consumed_at IS NULL
            ORDER BY created_at DESC
            LIMIT 1
            FOR UPDATE
            "#,
            admin_id.as_uuid(),
        )
        .fetch_optional(&mut *self.tx)
        .await
        .map_err(map_sqlx)?;

        let Some(row) = row else {
            return Ok(None);
        };
        Ok(Some(AdminOtpChallenge {
            id: OtpChallengeId::from_uuid(row.id),
            admin_id: AdminId::from_uuid(row.admin_id),
            code_hash: OtpCodeHash::new(row.code_hash),
            expires_at: row.expires_at,
            attempts: row.attempts,
            max_attempts: row.max_attempts,
            consumed_at: row.consumed_at,
            created_at: row.created_at,
        }))
    }

    async fn save_admin_challenge(
        &mut self,
        challenge: &AdminOtpChallenge,
    ) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            UPDATE admin_otp_challenges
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

    async fn create_admin_session(&mut self, session: &AdminSession) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO admin_sessions
                (id, admin_id, created_at, last_used_at, absolute_expires_at,
                 revoked_at, revoked_reason, user_agent, ip)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)
            "#,
            session.id.as_uuid(),
            session.admin_id.as_uuid(),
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

    async fn insert_admin_refresh_token(
        &mut self,
        token: &RefreshTokenRecord,
    ) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            INSERT INTO admin_refresh_tokens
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

    async fn find_admin_refresh_token_by_hash_for_update(
        &mut self,
        hash: &RefreshTokenHash,
    ) -> Result<Option<RefreshTokenRecord>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, session_id, token_hash, created_at, expires_at, consumed_at, replaced_by
            FROM admin_refresh_tokens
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

    async fn find_admin_session_for_update(
        &mut self,
        id: SessionId,
    ) -> Result<Option<AdminSession>, DomainError> {
        let row = sqlx::query!(
            r#"
            SELECT id, admin_id, created_at, last_used_at, absolute_expires_at,
                   revoked_at, revoked_reason, user_agent, ip
            FROM admin_sessions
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
        Ok(Some(AdminSession {
            id: SessionId::from_uuid(row.id),
            admin_id: AdminId::from_uuid(row.admin_id),
            created_at: row.created_at,
            last_used_at: row.last_used_at,
            absolute_expires_at: row.absolute_expires_at,
            revoked_at: row.revoked_at,
            revoked_reason,
            user_agent: row.user_agent,
            ip: row.ip,
        }))
    }

    async fn consume_admin_refresh_token(
        &mut self,
        token: &RefreshTokenRecord,
    ) -> Result<(), DomainError> {
        sqlx::query!(
            r#"
            UPDATE admin_refresh_tokens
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

    async fn touch_admin_session(
        &mut self,
        id: SessionId,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        // Only last_used_at. Never touch absolute_expires_at — the cap is what
        // forces periodic re-authentication.
        sqlx::query!(
            r#"
            UPDATE admin_sessions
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

    async fn revoke_admin_session(
        &mut self,
        id: SessionId,
        reason: SessionRevocationReason,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        // First revocation wins: WHERE revoked_at IS NULL preserves the
        // original reason/time — a later logout must not overwrite an earlier
        // reuse_detected and hide the theft signal.
        sqlx::query!(
            r#"
            UPDATE admin_sessions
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

    async fn revoke_all_admin_sessions_for_admin(
        &mut self,
        admin_id: AdminId,
        reason: SessionRevocationReason,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        // Lock the affected rows in id order so this bulk revoke
        // cannot deadlock against a concurrent single-session lock.
        sqlx::query!(
            r#"
            UPDATE admin_sessions
            SET revoked_at = $2, revoked_reason = $3
            WHERE id IN (
                SELECT id FROM admin_sessions
                WHERE admin_id = $1 AND revoked_at IS NULL
                ORDER BY id
                FOR UPDATE
            )
            "#,
            admin_id.as_uuid(),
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
    use crate::postgres::identity::{PgAdminOtpChallengeRepository, PgAdminRepository};
    use chrono::{Duration, Utc};
    use kudicall_common::{RefreshTokenId, SessionId};
    use kudicall_domain::identity::{
        Admin, AdminOtpChallenge, AdminOtpChallengeRepository, AdminRepository, AdminSession,
        RefreshTokenHash, RefreshTokenRecord,
    };

    async fn seed_admin(pool: &PgPool, email: &str) -> AdminId {
        seed_admin_with_role(pool, email, AdminRole::SuperAdmin).await
    }

    async fn seed_admin_with_role(pool: &PgPool, email: &str, role: AdminRole) -> AdminId {
        let admin = Admin::register(
            AdminId::generate(),
            Email::parse(email).unwrap(),
            PasswordHash::new("$argon2id$v=19$stub".to_string()),
            role,
            Utc::now(),
        );
        PgAdminRepository::new(pool.clone())
            .insert(&admin)
            .await
            .unwrap();
        admin.id
    }

    /// Seed a challenge at `created_at` whose code_hash is `[marker; 32]`, so a
    /// test can identify which challenge was returned without depending on
    /// timestamp precision (Postgres truncates to microseconds).
    async fn seed_challenge(
        pool: &PgPool,
        admin_id: AdminId,
        created_at: chrono::DateTime<Utc>,
        marker: u8,
    ) {
        let mut c = AdminOtpChallenge::new(
            OtpChallengeId::generate(),
            admin_id,
            OtpCodeHash::new(vec![marker; 32]),
            created_at,
            Duration::minutes(10),
            5,
        );
        c.created_at = created_at;
        PgAdminOtpChallengeRepository::new(pool.clone())
            .insert(&c)
            .await
            .unwrap();
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn verify_flow_consumes_and_opens_a_session_atomically(pool: PgPool) {
        let now = Utc::now();
        let admin_id = seed_admin(&pool, "admin@kudicall.com").await;
        seed_challenge(&pool, admin_id, now, 9).await;

        let uow = PgAdminUnitOfWork::new(pool.clone());
        let mut tx = uow.begin().await.unwrap();

        let admin = tx
            .find_admin_by_email(&Email::parse("admin@kudicall.com").unwrap())
            .await
            .unwrap()
            .expect("admin present");
        assert_eq!(admin.id, admin_id);

        let mut challenge = tx
            .find_latest_admin_challenge_for_update(admin_id)
            .await
            .unwrap()
            .expect("challenge present");
        assert!(!challenge.is_consumed());

        challenge.consume(now);
        tx.save_admin_challenge(&challenge).await.unwrap();

        let session = AdminSession::open(
            SessionId::generate(),
            admin_id,
            now,
            Duration::days(90),
            None,
            None,
        );
        let token = RefreshTokenRecord::issue(
            RefreshTokenId::generate(),
            session.id,
            RefreshTokenHash::new(vec![3; 32]),
            now,
            Duration::days(30),
        );
        tx.create_admin_session(&session).await.unwrap();
        tx.insert_admin_refresh_token(&token).await.unwrap();
        tx.commit().await.unwrap();

        // After commit: the challenge is consumed (no longer the latest active),
        // and exactly one session + one refresh token were persisted.
        let mut tx2 = uow.begin().await.unwrap();
        assert!(tx2
            .find_latest_admin_challenge_for_update(admin_id)
            .await
            .unwrap()
            .is_none());
        tx2.commit().await.unwrap();

        let sessions = sqlx::query_scalar!(
            r#"SELECT COUNT(*) AS "c!" FROM admin_sessions WHERE admin_id = $1"#,
            admin_id.as_uuid(),
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(sessions, 1);
        let tokens = sqlx::query_scalar!(
            r#"SELECT COUNT(*) AS "c!" FROM admin_refresh_tokens WHERE session_id = $1"#,
            session.id.as_uuid(),
        )
        .fetch_one(&pool)
        .await
        .unwrap();
        assert_eq!(tokens, 1);
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_latest_returns_the_newest_unconsumed_challenge(pool: PgPool) {
        let now = Utc::now();
        let admin_id = seed_admin(&pool, "admin@kudicall.com").await;
        // An older (marker 1) and a newer (marker 2) challenge; the lock must
        // return the newer one.
        seed_challenge(&pool, admin_id, now - Duration::minutes(5), 1).await;
        seed_challenge(&pool, admin_id, now, 2).await;

        let uow = PgAdminUnitOfWork::new(pool.clone());
        let mut tx = uow.begin().await.unwrap();
        let latest = tx
            .find_latest_admin_challenge_for_update(admin_id)
            .await
            .unwrap()
            .expect("a challenge");
        assert_eq!(latest.code_hash.as_bytes(), &[2u8; 32]);
        tx.commit().await.unwrap();
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn missing_admin_challenge_is_none(pool: PgPool) {
        let admin_id = seed_admin(&pool, "admin@kudicall.com").await;
        let uow = PgAdminUnitOfWork::new(pool);
        let mut tx = uow.begin().await.unwrap();
        assert!(tx
            .find_latest_admin_challenge_for_update(admin_id)
            .await
            .unwrap()
            .is_none());
        tx.commit().await.unwrap();
    }

    async fn seed_session(pool: &PgPool, admin_id: AdminId) -> SessionId {
        let session = AdminSession::open(
            SessionId::generate(),
            admin_id,
            Utc::now(),
            Duration::days(90),
            None,
            None,
        );
        let uow = PgAdminUnitOfWork::new(pool.clone());
        let mut tx = uow.begin().await.unwrap();
        tx.create_admin_session(&session).await.unwrap();
        tx.commit().await.unwrap();
        session.id
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn rotation_inserts_consumes_and_chains(pool: PgPool) {
        let admin_id = seed_admin(&pool, "admin@kudicall.com").await;
        let session_id = seed_session(&pool, admin_id).await;
        let now = Utc::now();
        let old = RefreshTokenRecord::issue(
            RefreshTokenId::generate(),
            session_id,
            RefreshTokenHash::new(vec![1; 32]),
            now,
            Duration::days(30),
        );
        let new = RefreshTokenRecord::issue(
            RefreshTokenId::generate(),
            session_id,
            RefreshTokenHash::new(vec![2; 32]),
            now,
            Duration::days(30),
        );

        let uow = PgAdminUnitOfWork::new(pool.clone());
        let mut tx = uow.begin().await.unwrap();
        tx.insert_admin_refresh_token(&old).await.unwrap();
        tx.insert_admin_refresh_token(&new).await.unwrap();
        let mut consumed = old.clone();
        consumed.consume(now, new.id);
        tx.consume_admin_refresh_token(&consumed).await.unwrap();
        tx.commit().await.unwrap();

        let mut tx = uow.begin().await.unwrap();
        let read_old = tx
            .find_admin_refresh_token_by_hash_for_update(&RefreshTokenHash::new(vec![1; 32]))
            .await
            .unwrap()
            .unwrap();
        assert!(read_old.is_consumed());
        assert_eq!(read_old.replaced_by, Some(new.id));
        let read_new = tx
            .find_admin_refresh_token_by_hash_for_update(&RefreshTokenHash::new(vec![2; 32]))
            .await
            .unwrap()
            .unwrap();
        assert!(!read_new.is_consumed());
        tx.commit().await.unwrap();
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn consuming_before_inserting_violates_the_fk(pool: PgPool) {
        let admin_id = seed_admin(&pool, "admin@kudicall.com").await;
        let session_id = seed_session(&pool, admin_id).await;
        let now = Utc::now();
        let old = RefreshTokenRecord::issue(
            RefreshTokenId::generate(),
            session_id,
            RefreshTokenHash::new(vec![1; 32]),
            now,
            Duration::days(30),
        );
        let uow = PgAdminUnitOfWork::new(pool.clone());
        let mut tx = uow.begin().await.unwrap();
        tx.insert_admin_refresh_token(&old).await.unwrap();
        // Point replaced_by at a row that was never inserted — the self-FK must
        // reject this (proves invariant 3 is enforced by the database).
        let mut consumed = old;
        consumed.consume(now, RefreshTokenId::generate());
        let err = tx.consume_admin_refresh_token(&consumed).await.unwrap_err();
        assert!(matches!(err, DomainError::Storage(_)));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_refresh_token_by_hash_returns_the_right_row(pool: PgPool) {
        let admin1 = seed_admin(&pool, "admin1@kudicall.com").await;
        let admin2 = seed_admin(&pool, "admin2@kudicall.com").await;
        let s1 = seed_session(&pool, admin1).await;
        let s2 = seed_session(&pool, admin2).await;
        let now = Utc::now();
        let t1 = RefreshTokenRecord::issue(
            RefreshTokenId::generate(),
            s1,
            RefreshTokenHash::new(vec![1; 32]),
            now,
            Duration::days(30),
        );
        let t2 = RefreshTokenRecord::issue(
            RefreshTokenId::generate(),
            s2,
            RefreshTokenHash::new(vec![2; 32]),
            now,
            Duration::days(30),
        );
        let uow = PgAdminUnitOfWork::new(pool.clone());
        let mut tx = uow.begin().await.unwrap();
        tx.insert_admin_refresh_token(&t1).await.unwrap();
        tx.insert_admin_refresh_token(&t2).await.unwrap();
        tx.commit().await.unwrap();

        let mut tx = uow.begin().await.unwrap();
        let found = tx
            .find_admin_refresh_token_by_hash_for_update(&RefreshTokenHash::new(vec![1; 32]))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(found.id, t1.id);
        assert_eq!(found.session_id, s1);
        tx.commit().await.unwrap();
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn revoke_admin_session_is_first_wins(pool: PgPool) {
        let admin_id = seed_admin(&pool, "admin@kudicall.com").await;
        let session_id = seed_session(&pool, admin_id).await;
        let now = Utc::now();
        let uow = PgAdminUnitOfWork::new(pool.clone());

        let mut tx = uow.begin().await.unwrap();
        tx.revoke_admin_session(session_id, SessionRevocationReason::ReuseDetected, now)
            .await
            .unwrap();
        tx.commit().await.unwrap();

        // Read back the first revocation's timestamp as Postgres stored it
        // (truncated to microseconds) rather than comparing against the
        // nanosecond-precision `now` still held in memory.
        let mut tx = uow.begin().await.unwrap();
        let after_first = tx
            .find_admin_session_for_update(session_id)
            .await
            .unwrap()
            .unwrap();
        tx.commit().await.unwrap();

        let mut tx = uow.begin().await.unwrap();
        tx.revoke_admin_session(
            session_id,
            SessionRevocationReason::Logout,
            now + Duration::minutes(5),
        )
        .await
        .unwrap();
        tx.commit().await.unwrap();

        let mut tx = uow.begin().await.unwrap();
        let s = tx
            .find_admin_session_for_update(session_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            s.revoked_reason,
            Some(SessionRevocationReason::ReuseDetected)
        );
        assert_eq!(s.revoked_at, after_first.revoked_at);
        tx.commit().await.unwrap();
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn revoke_all_only_touches_that_admin(pool: PgPool) {
        let admin1 = seed_admin(&pool, "admin1@kudicall.com").await;
        let admin2 = seed_admin(&pool, "admin2@kudicall.com").await;
        let a1s1 = seed_session(&pool, admin1).await;
        let a1s2 = seed_session(&pool, admin1).await;
        let a2s1 = seed_session(&pool, admin2).await;
        let a2s2 = seed_session(&pool, admin2).await;
        let now = Utc::now();

        let uow = PgAdminUnitOfWork::new(pool.clone());
        let mut tx = uow.begin().await.unwrap();
        tx.revoke_all_admin_sessions_for_admin(admin1, SessionRevocationReason::LogoutAll, now)
            .await
            .unwrap();
        tx.commit().await.unwrap();

        let mut tx = uow.begin().await.unwrap();
        for id in [a1s1, a1s2] {
            let s = tx.find_admin_session_for_update(id).await.unwrap().unwrap();
            assert!(s.is_revoked(), "admin1's sessions must be revoked");
        }
        for id in [a2s1, a2s2] {
            let s = tx.find_admin_session_for_update(id).await.unwrap().unwrap();
            assert!(!s.is_revoked(), "admin2's sessions must survive");
        }
        tx.commit().await.unwrap();
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn touch_does_not_move_the_absolute_cap(pool: PgPool) {
        let admin_id = seed_admin(&pool, "admin@kudicall.com").await;
        let session_id = seed_session(&pool, admin_id).await;
        let uow = PgAdminUnitOfWork::new(pool.clone());

        let mut tx = uow.begin().await.unwrap();
        let before = tx
            .find_admin_session_for_update(session_id)
            .await
            .unwrap()
            .unwrap();
        tx.commit().await.unwrap();

        let touched_at = before.last_used_at + Duration::minutes(10);
        let mut tx = uow.begin().await.unwrap();
        tx.touch_admin_session(session_id, touched_at)
            .await
            .unwrap();
        tx.commit().await.unwrap();

        let mut tx = uow.begin().await.unwrap();
        let after = tx
            .find_admin_session_for_update(session_id)
            .await
            .unwrap()
            .unwrap();
        assert_eq!(after.last_used_at, touched_at);
        assert_eq!(after.absolute_expires_at, before.absolute_expires_at);
        tx.commit().await.unwrap();
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn find_admin_by_id_returns_the_role(pool: PgPool) {
        let uow = PgAdminUnitOfWork::new(pool.clone());
        for (i, role) in AdminRole::ALL.into_iter().enumerate() {
            let email = format!("admin{i}@kudicall.com");
            let admin_id = seed_admin_with_role(&pool, &email, role).await;
            let mut tx = uow.begin().await.unwrap();
            let found = tx.find_admin_by_id(admin_id).await.unwrap().unwrap();
            assert_eq!(found.role, role);
            tx.commit().await.unwrap();
        }
    }
}

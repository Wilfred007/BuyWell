//! The `AdminRefreshSession` use case: exchange a valid admin refresh token for
//! a new admin access token and a rotated refresh token, detecting reuse (theft)
//! and killing the session family when it occurs. The admin twin of
//! [`RefreshSession`](crate::identity::refresh_session::RefreshSession); the
//! semantics are identical and must stay identical.

use std::sync::Arc;

use kudicall_common::{Clock, RefreshTokenId};
use kudicall_domain::identity::{
    AccessToken, AdminStatus, AdminUnitOfWork, RefreshToken, RefreshTokenGenerator,
    RefreshTokenHasher, RefreshTokenRecord, SessionRevocationReason, TokenIssuer,
};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;
use crate::identity::policy::SessionPolicy;

/// Input: the raw admin refresh token the client presents.
pub struct AdminRefreshSessionCommand {
    /// The opaque refresh token from the admin panel.
    pub refresh_token: String,
}

/// Output: the new admin access token and the rotated refresh token, with
/// lifetimes.
#[derive(Debug)]
pub struct AdminRefreshSessionResult {
    /// The newly signed admin access token.
    pub access_token: AccessToken,
    /// The rotated refresh token (returned once, to its owner).
    pub refresh_token: RefreshToken,
    /// Seconds until the access token expires.
    pub access_expires_in_secs: i64,
    /// Seconds until the rotated refresh token's idle expiry.
    pub refresh_expires_in_secs: i64,
}

/// Rotates an admin refresh token and issues a fresh admin access token.
pub struct AdminRefreshSession {
    uow: Arc<dyn AdminUnitOfWork>,
    token_issuer: Arc<dyn TokenIssuer>,
    generator: Arc<dyn RefreshTokenGenerator>,
    hasher: Arc<dyn RefreshTokenHasher>,
    clock: Arc<dyn Clock>,
    session_policy: SessionPolicy,
}

impl AdminRefreshSession {
    /// Wire the use case with its ports and session policy.
    pub fn new(
        uow: Arc<dyn AdminUnitOfWork>,
        token_issuer: Arc<dyn TokenIssuer>,
        generator: Arc<dyn RefreshTokenGenerator>,
        hasher: Arc<dyn RefreshTokenHasher>,
        clock: Arc<dyn Clock>,
        session_policy: SessionPolicy,
    ) -> Self {
        Self {
            uow,
            token_issuer,
            generator,
            hasher,
            clock,
            session_policy,
        }
    }

    /// Rotate the presented admin refresh token.
    ///
    /// # Transaction boundary
    /// One transaction covers: locking the presented token row (`FOR UPDATE`),
    /// locking its session, the reuse check, and either the family revocation
    /// (reuse) or the rotate (insert new + consume old + touch session). The
    /// access token is signed **after** commit — no I/O inside the transaction.
    ///
    /// # Errors
    /// - [`UseCaseError::RefreshInvalid`] if the token is unknown, idle-expired,
    ///   its session is revoked or past its absolute cap, or the admin is no
    ///   longer active.
    /// - [`UseCaseError::RefreshReuseDetected`] if an already-consumed token is
    ///   replayed; the session is revoked as a committed side effect.
    pub async fn execute(
        &self,
        cmd: AdminRefreshSessionCommand,
    ) -> Result<AdminRefreshSessionResult, UseCaseError> {
        let now = self.clock.now();
        let presented = RefreshToken::new(cmd.refresh_token);
        let hash = self.hasher.hash(&presented);

        let mut tx = self.uow.begin().await?;

        let record = tx
            .find_admin_refresh_token_by_hash_for_update(&hash)
            .await?
            .ok_or(UseCaseError::RefreshInvalid)?;

        let session = tx
            .find_admin_session_for_update(record.session_id)
            .await?
            .ok_or_else(|| {
                UseCaseError::Domain(DomainError::Storage(
                    "admin refresh token references a missing session".to_string(),
                ))
            })?;

        // Reuse: a consumed token replayed → kill the family. The revocation is
        // COMMITTED before the error is returned; dropping the tx here would
        // roll the revocation back and leave a stolen family alive.
        if record.is_consumed() {
            tx.revoke_admin_session(session.id, SessionRevocationReason::ReuseDetected, now)
                .await?;
            tx.commit().await?;
            tracing::warn!(
                session_id = %session.id,
                "admin refresh token reuse detected; admin session family revoked"
            );
            return Err(UseCaseError::RefreshReuseDetected);
        }

        // The session must be usable and the token not idle-expired. No state
        // change on this path — dropping the tx rolls back the row locks.
        if !session.is_active(now) || record.is_expired(now) {
            return Err(UseCaseError::RefreshInvalid);
        }

        // Load the admin for the access-token claims (still inside the tx), so a
        // role change takes effect on the next rotation.
        let admin = tx
            .find_admin_by_id(session.admin_id)
            .await?
            .ok_or_else(|| {
                UseCaseError::Domain(DomainError::Storage(
                    "admin session references a missing admin".to_string(),
                ))
            })?;

        // A deactivated admin may not refresh. Deliberately stricter than the
        // user path, which does not gate on UserStatus (spec OQ-5). Note this
        // does NOT consult `is_locked`: the password lockout guards the password
        // path only, and coupling it here would let anyone who knows an admin's
        // email log that admin out by spamming wrong passwords (spec §3.9 #9).
        if admin.status != AdminStatus::Active {
            return Err(UseCaseError::RefreshInvalid);
        }

        // Rotate: mint the replacement, consume the old (chained), touch session.
        let raw_new = self.generator.generate();
        let new_hash = self.hasher.hash(&raw_new);
        let new_record = RefreshTokenRecord::issue(
            RefreshTokenId::generate(),
            session.id,
            new_hash,
            now,
            self.session_policy.refresh_ttl,
        );
        let new_expires_at = new_record.expires_at;

        // Insert the replacement FIRST: `admin_refresh_tokens.replaced_by` is a
        // foreign key into the same table, so the new row must exist before the
        // old row can point at it.
        tx.insert_admin_refresh_token(&new_record).await?;
        let mut consumed = record;
        consumed.consume(now, new_record.id);
        tx.consume_admin_refresh_token(&consumed).await?;
        tx.touch_admin_session(session.id, now).await?;
        tx.commit().await?;

        // After commit: pure signing.
        let access_token = self.token_issuer.issue_admin_access(&admin)?;
        let access_expires_in_secs = access_token.expires_in_secs(now);

        Ok(AdminRefreshSessionResult {
            access_token,
            refresh_token: raw_new,
            access_expires_in_secs,
            refresh_expires_in_secs: (new_expires_at - now).num_seconds().max(0),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::testing::*;
    use chrono::{Duration, TimeZone, Utc};
    use kudicall_common::{AdminId, SessionId, TestClock};
    use kudicall_domain::identity::{
        Admin, AdminRole, AdminSession, Email, PasswordHash, RefreshTokenHash, RefreshTokenHasher,
    };
    use std::sync::{Arc, Mutex};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    /// Seed an admin + admin session + one active admin refresh token whose raw
    /// form is `raw`. Returns the store and the admin's id.
    fn seed(raw: &str, cap_days: i64, ttl_days: i64) -> (SharedStore, AdminId) {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let admin = Admin::register(
            AdminId::generate(),
            Email::parse("admin@kudicall.com").unwrap(),
            PasswordHash::new("hash:x".to_string()),
            AdminRole::SuperAdmin,
            t0(),
        );
        let admin_id = admin.id;
        let session = AdminSession::open(
            SessionId::generate(),
            admin_id,
            t0(),
            Duration::days(cap_days),
            None,
            None,
        );
        let hasher = FakeRefreshTokenHasher;
        let record = RefreshTokenRecord::issue(
            kudicall_common::RefreshTokenId::generate(),
            session.id,
            hasher.hash(&RefreshToken::new(raw)),
            t0(),
            Duration::days(ttl_days),
        );
        let mut s = store.lock().unwrap();
        s.admins.push(admin);
        s.admin_sessions.push(session);
        s.admin_refresh_tokens.push(record);
        drop(s);
        (store, admin_id)
    }

    fn build(store: SharedStore, clock: Arc<TestClock>) -> AdminRefreshSession {
        AdminRefreshSession::new(
            Arc::new(InMemoryAdminUnitOfWork { store }),
            Arc::new(FakeTokenIssuer {
                expires_at: t0() + Duration::minutes(15),
            }),
            Arc::new(FakeRefreshTokenGenerator::new()),
            Arc::new(FakeRefreshTokenHasher),
            clock,
            SessionPolicy::default(),
        )
    }

    fn cmd(raw: &str) -> AdminRefreshSessionCommand {
        AdminRefreshSessionCommand {
            refresh_token: raw.to_string(),
        }
    }

    #[tokio::test]
    async fn happy_path_rotates_and_issues_new_tokens() {
        let (store, _admin_id) = seed("refresh-seed", 90, 30);
        let clock = Arc::new(TestClock::new(t0()));
        let out = build(store.clone(), clock)
            .execute(cmd("refresh-seed"))
            .await
            .unwrap();
        assert_eq!(out.refresh_token.expose(), "refresh-0");
        assert!(out.access_expires_in_secs > 0);

        let s = store.lock().unwrap();
        assert_eq!(s.admin_refresh_tokens.len(), 2);
        let old = s
            .admin_refresh_tokens
            .iter()
            .find(|t| t.token_hash == RefreshTokenHash::new(b"refresh-seed".to_vec()))
            .unwrap();
        assert!(old.is_consumed());
        assert!(old.replaced_by.is_some());
    }

    #[tokio::test]
    async fn replaying_a_consumed_token_kills_the_family() {
        let (store, _admin_id) = seed("refresh-seed", 90, 30);
        let clock = Arc::new(TestClock::new(t0()));
        let uc = build(store.clone(), clock);
        // first rotate consumes "refresh-seed" and issues "refresh-0"
        uc.execute(cmd("refresh-seed")).await.unwrap();
        // replay the now-consumed "refresh-seed" → reuse detected
        let err = uc.execute(cmd("refresh-seed")).await.unwrap_err();
        assert!(matches!(err, UseCaseError::RefreshReuseDetected));
        {
            let s = store.lock().unwrap();
            assert!(s.admin_sessions[0].is_revoked());
            assert_eq!(
                s.admin_sessions[0].revoked_reason,
                Some(SessionRevocationReason::ReuseDetected)
            );
        }
        // and the previously-valid "refresh-0" can no longer refresh (session dead)
        let err2 = uc.execute(cmd("refresh-0")).await.unwrap_err();
        assert!(matches!(err2, UseCaseError::RefreshInvalid));
    }

    #[tokio::test]
    async fn unknown_token_is_invalid() {
        let (store, _admin_id) = seed("refresh-seed", 90, 30);
        let clock = Arc::new(TestClock::new(t0()));
        let err = build(store, clock)
            .execute(cmd("no-such-token"))
            .await
            .unwrap_err();
        assert!(matches!(err, UseCaseError::RefreshInvalid));
    }

    #[tokio::test]
    async fn idle_expired_token_is_invalid() {
        let (store, _admin_id) = seed("refresh-seed", 90, 30);
        let clock = Arc::new(TestClock::new(t0() + Duration::days(31)));
        let err = build(store, clock)
            .execute(cmd("refresh-seed"))
            .await
            .unwrap_err();
        assert!(matches!(err, UseCaseError::RefreshInvalid));
    }

    #[tokio::test]
    async fn past_absolute_cap_is_invalid() {
        let (store, _admin_id) = seed("refresh-seed", 1, 30);
        let clock = Arc::new(TestClock::new(t0() + Duration::days(2)));
        let err = build(store, clock)
            .execute(cmd("refresh-seed"))
            .await
            .unwrap_err();
        assert!(matches!(err, UseCaseError::RefreshInvalid));
    }

    #[tokio::test]
    async fn inactive_admin_cannot_refresh() {
        let (store, admin_id) = seed("refresh-seed", 90, 30);
        {
            let mut s = store.lock().unwrap();
            let a = s.admins.iter_mut().find(|a| a.id == admin_id).unwrap();
            a.status = kudicall_domain::identity::AdminStatus::Inactive;
        }
        let clock = Arc::new(TestClock::new(t0()));
        let err = build(store.clone(), clock)
            .execute(cmd("refresh-seed"))
            .await
            .unwrap_err();
        assert!(matches!(err, UseCaseError::RefreshInvalid));
        // nothing was rotated
        assert_eq!(store.lock().unwrap().admin_refresh_tokens.len(), 1);
    }

    #[tokio::test]
    async fn locked_admin_can_still_refresh() {
        let (store, admin_id) = seed("refresh-seed", 90, 30);
        {
            let mut s = store.lock().unwrap();
            let a = s.admins.iter_mut().find(|a| a.id == admin_id).unwrap();
            a.locked_until = Some(t0() + Duration::hours(1));
        }
        let clock = Arc::new(TestClock::new(t0()));
        let out = build(store.clone(), clock)
            .execute(cmd("refresh-seed"))
            .await
            .unwrap();
        assert_eq!(out.refresh_token.expose(), "refresh-0");
    }

    #[tokio::test]
    async fn rotation_signs_the_current_role() {
        let (store, admin_id) = seed("refresh-seed", 90, 30);
        let clock = Arc::new(TestClock::new(t0()));
        let uc = build(store.clone(), clock);

        let first = uc.execute(cmd("refresh-seed")).await.unwrap();
        assert!(first.access_token.token.contains("superadmin"));

        {
            let mut s = store.lock().unwrap();
            let a = s.admins.iter_mut().find(|a| a.id == admin_id).unwrap();
            a.role = AdminRole::Support;
        }

        let second = uc.execute(cmd("refresh-0")).await.unwrap();
        assert!(second.access_token.token.contains("support"));
    }

    #[tokio::test]
    async fn touching_does_not_extend_the_absolute_cap() {
        let (store, _admin_id) = seed("refresh-seed", 90, 30);
        let clock = Arc::new(TestClock::new(t0()));
        let before_cap = store.lock().unwrap().admin_sessions[0].absolute_expires_at;

        build(store.clone(), clock)
            .execute(cmd("refresh-seed"))
            .await
            .unwrap();

        let s = store.lock().unwrap();
        assert_eq!(s.admin_sessions[0].absolute_expires_at, before_cap);
        assert_eq!(s.admin_sessions[0].last_used_at, t0());
    }
}

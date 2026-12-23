//! The `AdminLogout` and `AdminLogoutAll` use cases: revoke the admin session
//! behind a refresh token, or every session belonging to that token's admin.
//! Both are idempotent and reveal nothing about whether the token was valid
//! (no oracle) — the admin twins of `Logout`/`LogoutAll`.

use std::sync::Arc;

use kudicall_common::Clock;
use kudicall_domain::identity::{
    AdminUnitOfWork, RefreshToken, RefreshTokenHasher, SessionRevocationReason,
};

use crate::error::UseCaseError;

/// Input: the raw admin refresh token identifying the session.
pub struct AdminLogoutCommand {
    /// The opaque refresh token from the admin panel.
    pub refresh_token: String,
}

/// Revokes the single admin session behind a refresh token.
pub struct AdminLogout {
    uow: Arc<dyn AdminUnitOfWork>,
    hasher: Arc<dyn RefreshTokenHasher>,
    clock: Arc<dyn Clock>,
}

impl AdminLogout {
    /// Wire the use case with its ports.
    pub fn new(
        uow: Arc<dyn AdminUnitOfWork>,
        hasher: Arc<dyn RefreshTokenHasher>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self { uow, hasher, clock }
    }

    /// Revoke the admin session behind the presented token. Idempotent: an
    /// unknown or already-revoked token still succeeds and reveals nothing.
    ///
    /// # Transaction boundary
    /// One transaction: look up the token (`FOR UPDATE`) and, if present, revoke
    /// its session. Commit always — including on the not-found path, so the two
    /// outcomes are indistinguishable in timing and effect.
    pub async fn execute(&self, cmd: AdminLogoutCommand) -> Result<(), UseCaseError> {
        let now = self.clock.now();
        let hash = self.hasher.hash(&RefreshToken::new(cmd.refresh_token));

        let mut tx = self.uow.begin().await?;
        if let Some(record) = tx
            .find_admin_refresh_token_by_hash_for_update(&hash)
            .await?
        {
            tx.revoke_admin_session(record.session_id, SessionRevocationReason::Logout, now)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

/// Revokes every session belonging to a refresh token's admin.
pub struct AdminLogoutAll {
    uow: Arc<dyn AdminUnitOfWork>,
    hasher: Arc<dyn RefreshTokenHasher>,
    clock: Arc<dyn Clock>,
}

impl AdminLogoutAll {
    /// Wire the use case with its ports.
    pub fn new(
        uow: Arc<dyn AdminUnitOfWork>,
        hasher: Arc<dyn RefreshTokenHasher>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self { uow, hasher, clock }
    }

    /// Revoke all of the token-owner's admin sessions. Idempotent; no oracle.
    ///
    /// # Transaction boundary
    /// One transaction: look up the token (`FOR UPDATE`), resolve its session's
    /// admin, and revoke all that admin's sessions. Commit always.
    pub async fn execute(&self, cmd: AdminLogoutCommand) -> Result<(), UseCaseError> {
        let now = self.clock.now();
        let hash = self.hasher.hash(&RefreshToken::new(cmd.refresh_token));

        let mut tx = self.uow.begin().await?;
        if let Some(record) = tx
            .find_admin_refresh_token_by_hash_for_update(&hash)
            .await?
        {
            if let Some(session) = tx.find_admin_session_for_update(record.session_id).await? {
                tx.revoke_all_admin_sessions_for_admin(
                    session.admin_id,
                    SessionRevocationReason::LogoutAll,
                    now,
                )
                .await?;
            }
        }
        tx.commit().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::testing::*;
    use chrono::{Duration, TimeZone, Utc};
    use kudicall_common::{AdminId, RefreshTokenId, SessionId, TestClock};
    use kudicall_domain::identity::{
        Admin, AdminRole, AdminSession, Email, PasswordHash, RefreshTokenHasher, RefreshTokenRecord,
    };
    use std::sync::{Arc, Mutex};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn admin(store: &SharedStore, email: &str) -> AdminId {
        let a = Admin::register(
            AdminId::generate(),
            Email::parse(email).unwrap(),
            PasswordHash::new("hash:x".to_string()),
            AdminRole::SuperAdmin,
            t0(),
        );
        let id = a.id;
        store.lock().unwrap().admins.push(a);
        id
    }

    fn session(store: &SharedStore, admin_id: AdminId) -> SessionId {
        let s = AdminSession::open(
            SessionId::generate(),
            admin_id,
            t0(),
            Duration::days(90),
            None,
            None,
        );
        let id = s.id;
        store.lock().unwrap().admin_sessions.push(s);
        id
    }

    fn token(store: &SharedStore, session_id: SessionId, raw: &str) {
        let record = RefreshTokenRecord::issue(
            RefreshTokenId::generate(),
            session_id,
            FakeRefreshTokenHasher.hash(&RefreshToken::new(raw)),
            t0(),
            Duration::days(30),
        );
        store.lock().unwrap().admin_refresh_tokens.push(record);
    }

    fn cmd(raw: &str) -> AdminLogoutCommand {
        AdminLogoutCommand {
            refresh_token: raw.to_string(),
        }
    }

    fn uow(store: &SharedStore) -> Arc<InMemoryAdminUnitOfWork> {
        Arc::new(InMemoryAdminUnitOfWork {
            store: store.clone(),
        })
    }

    #[tokio::test]
    async fn logout_revokes_only_that_session() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let admin_id = admin(&store, "admin@kudicall.com");
        let s1 = session(&store, admin_id);
        let s2 = session(&store, admin_id);
        token(&store, s1, "tok");

        AdminLogout::new(
            uow(&store),
            Arc::new(FakeRefreshTokenHasher),
            Arc::new(TestClock::new(t0())),
        )
        .execute(cmd("tok"))
        .await
        .unwrap();

        let s = store.lock().unwrap();
        assert!(s
            .admin_sessions
            .iter()
            .find(|x| x.id == s1)
            .unwrap()
            .is_revoked());
        assert!(!s
            .admin_sessions
            .iter()
            .find(|x| x.id == s2)
            .unwrap()
            .is_revoked());
    }

    #[tokio::test]
    async fn logout_all_revokes_every_session_of_that_admin() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let admin_id = admin(&store, "admin@kudicall.com");
        let s1 = session(&store, admin_id);
        let _s2 = session(&store, admin_id);
        token(&store, s1, "tok");

        AdminLogoutAll::new(
            uow(&store),
            Arc::new(FakeRefreshTokenHasher),
            Arc::new(TestClock::new(t0())),
        )
        .execute(cmd("tok"))
        .await
        .unwrap();

        let s = store.lock().unwrap();
        assert!(s
            .admin_sessions
            .iter()
            .filter(|x| x.admin_id == admin_id)
            .all(|x| x.is_revoked()));
    }

    #[tokio::test]
    async fn logout_all_does_not_touch_another_admin() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let admin1 = admin(&store, "admin1@kudicall.com");
        let admin2 = admin(&store, "admin2@kudicall.com");
        let s1 = session(&store, admin1);
        let other = session(&store, admin2);
        token(&store, s1, "tok");

        AdminLogoutAll::new(
            uow(&store),
            Arc::new(FakeRefreshTokenHasher),
            Arc::new(TestClock::new(t0())),
        )
        .execute(cmd("tok"))
        .await
        .unwrap();

        let s = store.lock().unwrap();
        assert!(!s
            .admin_sessions
            .iter()
            .find(|x| x.id == other)
            .unwrap()
            .is_revoked());
    }

    #[tokio::test]
    async fn logout_unknown_token_is_a_noop_success() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let admin_id = admin(&store, "admin@kudicall.com");
        let s1 = session(&store, admin_id);
        token(&store, s1, "tok");

        AdminLogout::new(
            uow(&store),
            Arc::new(FakeRefreshTokenHasher),
            Arc::new(TestClock::new(t0())),
        )
        .execute(cmd("not-the-token"))
        .await
        .unwrap();

        let s = store.lock().unwrap();
        assert!(!s
            .admin_sessions
            .iter()
            .find(|x| x.id == s1)
            .unwrap()
            .is_revoked());
    }

    #[tokio::test]
    async fn logout_is_idempotent_and_keeps_the_first_reason() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let admin_id = admin(&store, "admin@kudicall.com");
        let s1 = session(&store, admin_id);
        token(&store, s1, "tok");

        let hasher: Arc<dyn RefreshTokenHasher> = Arc::new(FakeRefreshTokenHasher);
        AdminLogout::new(uow(&store), hasher.clone(), Arc::new(TestClock::new(t0())))
            .execute(cmd("tok"))
            .await
            .unwrap();
        let first_revoked_at = store
            .lock()
            .unwrap()
            .admin_sessions
            .iter()
            .find(|x| x.id == s1)
            .unwrap()
            .revoked_at;

        AdminLogout::new(
            uow(&store),
            hasher,
            Arc::new(TestClock::new(t0() + Duration::minutes(5))),
        )
        .execute(cmd("tok"))
        .await
        .unwrap();

        let s = store.lock().unwrap();
        let session = s.admin_sessions.iter().find(|x| x.id == s1).unwrap();
        assert_eq!(
            session.revoked_reason,
            Some(SessionRevocationReason::Logout)
        );
        assert_eq!(session.revoked_at, first_revoked_at);
    }
}

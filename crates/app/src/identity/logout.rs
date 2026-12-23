//! The `Logout` and `LogoutAll` use cases: revoke the session behind a refresh
//! token, or every session belonging to that token's user. Both are idempotent
//! and reveal nothing about whether the token was valid (no oracle).

use std::sync::Arc;

use kudicall_common::Clock;
use kudicall_domain::identity::{
    IdentityUnitOfWork, RefreshToken, RefreshTokenHasher, SessionRevocationReason,
};

use crate::error::UseCaseError;

/// Input: the raw refresh token identifying the session.
pub struct LogoutCommand {
    /// The opaque refresh token from the client.
    pub refresh_token: String,
}

/// Revokes the single session behind a refresh token.
pub struct Logout {
    uow: Arc<dyn IdentityUnitOfWork>,
    hasher: Arc<dyn RefreshTokenHasher>,
    clock: Arc<dyn Clock>,
}

impl Logout {
    /// Wire the use case with its ports.
    pub fn new(
        uow: Arc<dyn IdentityUnitOfWork>,
        hasher: Arc<dyn RefreshTokenHasher>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self { uow, hasher, clock }
    }

    /// Revoke the session behind the presented token. Idempotent: an unknown or
    /// already-revoked token still succeeds and reveals nothing.
    ///
    /// # Transaction boundary
    /// One transaction: look up the token (`FOR UPDATE`) and, if present, revoke
    /// its session. Commit always.
    pub async fn execute(&self, cmd: LogoutCommand) -> Result<(), UseCaseError> {
        let now = self.clock.now();
        let hash = self.hasher.hash(&RefreshToken::new(cmd.refresh_token));

        let mut tx = self.uow.begin().await?;
        if let Some(record) = tx.find_refresh_token_by_hash_for_update(&hash).await? {
            tx.revoke_session(record.session_id, SessionRevocationReason::Logout, now)
                .await?;
        }
        tx.commit().await?;
        Ok(())
    }
}

/// Revokes every session belonging to a refresh token's user.
pub struct LogoutAll {
    uow: Arc<dyn IdentityUnitOfWork>,
    hasher: Arc<dyn RefreshTokenHasher>,
    clock: Arc<dyn Clock>,
}

impl LogoutAll {
    /// Wire the use case with its ports.
    pub fn new(
        uow: Arc<dyn IdentityUnitOfWork>,
        hasher: Arc<dyn RefreshTokenHasher>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self { uow, hasher, clock }
    }

    /// Revoke all of the token-owner's sessions. Idempotent; no oracle.
    ///
    /// # Transaction boundary
    /// One transaction: look up the token (`FOR UPDATE`), resolve its session's
    /// user, and revoke all that user's sessions. Commit always.
    pub async fn execute(&self, cmd: LogoutCommand) -> Result<(), UseCaseError> {
        let now = self.clock.now();
        let hash = self.hasher.hash(&RefreshToken::new(cmd.refresh_token));

        let mut tx = self.uow.begin().await?;
        if let Some(record) = tx.find_refresh_token_by_hash_for_update(&hash).await? {
            if let Some(session) = tx.find_session_for_update(record.session_id).await? {
                tx.revoke_all_sessions_for_user(
                    session.user_id,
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
    use kudicall_common::{RefreshTokenId, SessionId, TestClock, UserId};
    use kudicall_domain::identity::{
        PhoneNumber, RefreshTokenHasher, RefreshTokenRecord, Session, User,
    };
    use std::sync::{Arc, Mutex};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    /// Seed one user with two sessions; the first session owns refresh token
    /// `raw`. Returns (store, first_session_id).
    fn seed(raw: &str) -> (SharedStore, SessionId) {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let user = User::register(
            UserId::generate(),
            PhoneNumber::parse("+2348012345678").unwrap(),
            t0(),
        );
        let s1 = Session::open(
            SessionId::generate(),
            user.id,
            t0(),
            Duration::days(90),
            None,
            None,
        );
        let s2 = Session::open(
            SessionId::generate(),
            user.id,
            t0(),
            Duration::days(90),
            None,
            None,
        );
        let s1_id = s1.id;
        let record = RefreshTokenRecord::issue(
            RefreshTokenId::generate(),
            s1.id,
            FakeRefreshTokenHasher.hash(&RefreshToken::new(raw)),
            t0(),
            Duration::days(30),
        );
        let mut s = store.lock().unwrap();
        s.users.push(user);
        s.sessions.push(s1);
        s.sessions.push(s2);
        s.refresh_tokens.push(record);
        drop(s);
        (store, s1_id)
    }

    fn cmd(raw: &str) -> LogoutCommand {
        LogoutCommand {
            refresh_token: raw.to_string(),
        }
    }

    #[tokio::test]
    async fn logout_revokes_only_that_session() {
        let (store, s1_id) = seed("tok");
        let clock = Arc::new(TestClock::new(t0()));
        Logout::new(
            Arc::new(InMemoryIdentityUnitOfWork {
                store: store.clone(),
            }),
            Arc::new(FakeRefreshTokenHasher),
            clock,
        )
        .execute(cmd("tok"))
        .await
        .unwrap();

        let s = store.lock().unwrap();
        let s1 = s.sessions.iter().find(|x| x.id == s1_id).unwrap();
        let s2 = s.sessions.iter().find(|x| x.id != s1_id).unwrap();
        assert!(s1.is_revoked());
        assert!(!s2.is_revoked()); // the other session survives
    }

    #[tokio::test]
    async fn logout_all_revokes_every_session() {
        let (store, _s1_id) = seed("tok");
        let clock = Arc::new(TestClock::new(t0()));
        LogoutAll::new(
            Arc::new(InMemoryIdentityUnitOfWork {
                store: store.clone(),
            }),
            Arc::new(FakeRefreshTokenHasher),
            clock,
        )
        .execute(cmd("tok"))
        .await
        .unwrap();

        let s = store.lock().unwrap();
        assert!(s.sessions.iter().all(|x| x.is_revoked()));
    }

    #[tokio::test]
    async fn logout_unknown_token_is_a_noop_success() {
        let (store, s1_id) = seed("tok");
        let clock = Arc::new(TestClock::new(t0()));
        Logout::new(
            Arc::new(InMemoryIdentityUnitOfWork {
                store: store.clone(),
            }),
            Arc::new(FakeRefreshTokenHasher),
            clock,
        )
        .execute(cmd("not-the-token"))
        .await
        .unwrap(); // idempotent success

        let s = store.lock().unwrap();
        // nothing was revoked
        assert!(!s
            .sessions
            .iter()
            .find(|x| x.id == s1_id)
            .unwrap()
            .is_revoked());
    }
}

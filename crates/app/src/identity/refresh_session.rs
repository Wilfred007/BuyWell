//! The `RefreshSession` use case: exchange a valid refresh token for a new access
//! token and a rotated refresh token, detecting reuse (theft) and killing the
//! family when it occurs.

use std::sync::Arc;

use kudicall_common::{Clock, RefreshTokenId};
use kudicall_domain::identity::{
    AccessToken, IdentityUnitOfWork, RefreshToken, RefreshTokenGenerator, RefreshTokenHasher,
    RefreshTokenRecord, SessionRevocationReason, TokenIssuer,
};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;
use crate::identity::policy::SessionPolicy;

/// Input: the raw refresh token the client presents.
pub struct RefreshSessionCommand {
    /// The opaque refresh token from the client.
    pub refresh_token: String,
}

/// Output: the new access token and the rotated refresh token, with lifetimes.
#[derive(Debug)]
pub struct RefreshSessionResult {
    /// The newly signed access token.
    pub access_token: AccessToken,
    /// The rotated refresh token (returned once, to its owner).
    pub refresh_token: RefreshToken,
    /// Seconds until the access token expires.
    pub access_expires_in_secs: i64,
    /// Seconds until the rotated refresh token's idle expiry.
    pub refresh_expires_in_secs: i64,
}

/// Rotates a refresh token and issues a fresh access token.
pub struct RefreshSession {
    uow: Arc<dyn IdentityUnitOfWork>,
    token_issuer: Arc<dyn TokenIssuer>,
    generator: Arc<dyn RefreshTokenGenerator>,
    hasher: Arc<dyn RefreshTokenHasher>,
    clock: Arc<dyn Clock>,
    session_policy: SessionPolicy,
}

impl RefreshSession {
    /// Wire the use case with its ports and session policy.
    pub fn new(
        uow: Arc<dyn IdentityUnitOfWork>,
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

    /// Rotate the presented refresh token.
    ///
    /// # Transaction boundary
    /// One transaction covers: locking the presented token row (`FOR UPDATE`),
    /// locking its session, the reuse check, and either the family revocation
    /// (reuse) or the rotate (insert new + consume old + touch session). The
    /// access token is signed **after** commit (§2.1).
    ///
    /// # Errors
    /// - [`UseCaseError::RefreshInvalid`] if the token is unknown, idle-expired,
    ///   or its session is revoked or past its absolute cap.
    /// - [`UseCaseError::RefreshReuseDetected`] if an already-consumed token is
    ///   replayed after `SessionPolicy::reuse_grace`; the family is revoked as
    ///   a side effect. A replay inside the window is served a fresh token.
    pub async fn execute(
        &self,
        cmd: RefreshSessionCommand,
    ) -> Result<RefreshSessionResult, UseCaseError> {
        let now = self.clock.now();
        let presented = RefreshToken::new(cmd.refresh_token);
        let hash = self.hasher.hash(&presented);

        let mut tx = self.uow.begin().await?;

        let record = tx
            .find_refresh_token_by_hash_for_update(&hash)
            .await?
            .ok_or(UseCaseError::RefreshInvalid)?;

        let session = tx
            .find_session_for_update(record.session_id)
            .await?
            .ok_or_else(|| {
                UseCaseError::Domain(DomainError::Storage(
                    "refresh token references a missing session".to_string(),
                ))
            })?;

        // A consumed token replayed shortly after its rotation is almost always
        // a benign race (parallel refreshes after the access token expired, or
        // the rotated response was lost), not theft. Inside the grace window we
        // hand the caller a fresh token instead of revoking the session —
        // otherwise every such race logs the user out.
        let within_grace = record
            .consumed_at
            .is_some_and(|at| now - at < self.session_policy.reuse_grace);

        // Reuse outside the window: a consumed token replayed → kill the family.
        if record.is_consumed() && !within_grace {
            tx.revoke_session(session.id, SessionRevocationReason::ReuseDetected, now)
                .await?;
            tx.commit().await?;
            tracing::warn!(session_id = %session.id, "refresh token reuse detected; session family revoked");
            return Err(UseCaseError::RefreshReuseDetected);
        }

        // The session must be usable and the token not idle-expired. No state
        // change on this path — dropping the tx rolls back the row locks.
        if !session.is_active(now) || record.is_expired(now) {
            return Err(UseCaseError::RefreshInvalid);
        }

        // Load the user for the access-token claims (still inside the tx).
        let user = tx.find_user_by_id(session.user_id).await?.ok_or_else(|| {
            UseCaseError::Domain(DomainError::Storage(
                "session references a missing user".to_string(),
            ))
        })?;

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

        // Insert the replacement FIRST: `refresh_tokens.replaced_by` is a foreign
        // key to `refresh_tokens(id)`, so the new row must exist before the old
        // row can point at it.
        tx.insert_refresh_token(&new_record).await?;
        // A grace-window replay keeps the original rotation record as is, so
        // the first `consumed_at` still anchors the window.
        if !record.is_consumed() {
            let mut consumed = record;
            consumed.consume(now, new_record.id);
            tx.consume_refresh_token(&consumed).await?;
        }
        tx.touch_session(session.id, now).await?;
        tx.commit().await?;

        // After commit: pure signing.
        let access_token = self.token_issuer.issue_access(&user)?;
        let access_expires_in_secs = access_token.expires_in_secs(now);

        Ok(RefreshSessionResult {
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
    use kudicall_common::{SessionId, TestClock, UserId};
    use kudicall_domain::identity::{
        PhoneNumber, RefreshTokenHash, RefreshTokenHasher, RefreshTokenRecord, Session, User,
    };
    use std::sync::{Arc, Mutex};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    const PHONE: &str = "+2348012345678";

    /// Seed a user + session + one active refresh token whose raw form is `raw`.
    /// Returns the shared store.
    fn seed(raw: &str, cap_days: i64, ttl_days: i64) -> SharedStore {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let user = User::register(UserId::generate(), PhoneNumber::parse(PHONE).unwrap(), t0());
        let session = Session::open(
            SessionId::generate(),
            user.id,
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
        s.users.push(user);
        s.sessions.push(session);
        s.refresh_tokens.push(record);
        drop(s);
        store
    }

    fn build(store: SharedStore, clock: Arc<TestClock>) -> RefreshSession {
        RefreshSession::new(
            Arc::new(InMemoryIdentityUnitOfWork { store }),
            Arc::new(FakeTokenIssuer {
                expires_at: t0() + Duration::minutes(15),
            }),
            Arc::new(FakeRefreshTokenGenerator::new()),
            Arc::new(FakeRefreshTokenHasher),
            clock,
            SessionPolicy::default(),
        )
    }

    fn cmd(raw: &str) -> RefreshSessionCommand {
        RefreshSessionCommand {
            refresh_token: raw.to_string(),
        }
    }

    #[tokio::test]
    async fn happy_path_rotates_and_issues_new_tokens() {
        let store = seed("refresh-seed", 90, 30);
        let clock = Arc::new(TestClock::new(t0()));
        let out = build(store.clone(), clock)
            .execute(cmd("refresh-seed"))
            .await
            .unwrap();
        // a new, different refresh token
        assert_eq!(out.refresh_token.expose(), "refresh-0");
        assert!(out.access_expires_in_secs > 0);

        let s = store.lock().unwrap();
        // old token consumed, chained to the new one; new token present
        assert_eq!(s.refresh_tokens.len(), 2);
        let old = s
            .refresh_tokens
            .iter()
            .find(|t| t.token_hash == RefreshTokenHash::new(b"refresh-seed".to_vec()))
            .unwrap();
        assert!(old.is_consumed());
        assert!(old.replaced_by.is_some());
    }

    #[tokio::test]
    async fn replaying_a_consumed_token_kills_the_family() {
        let store = seed("refresh-seed", 90, 30);
        let clock = Arc::new(TestClock::new(t0()));
        let uc = build(store.clone(), clock.clone());
        // first rotate consumes "refresh-seed" and issues "refresh-0"
        uc.execute(cmd("refresh-seed")).await.unwrap();
        // replay well outside the grace window → treated as theft
        clock.advance(Duration::seconds(31));
        let err = uc.execute(cmd("refresh-seed")).await.unwrap_err();
        assert!(matches!(err, UseCaseError::RefreshReuseDetected));
        // the session is revoked with the reuse reason (scope the guard so it is
        // dropped before the next await — clippy::await_holding_lock)
        {
            let s = store.lock().unwrap();
            assert!(s.sessions[0].is_revoked());
            assert_eq!(
                s.sessions[0].revoked_reason,
                Some(SessionRevocationReason::ReuseDetected)
            );
        }
        // and the previously-valid "refresh-0" can no longer refresh (session dead)
        let err2 = uc.execute(cmd("refresh-0")).await.unwrap_err();
        assert!(matches!(err2, UseCaseError::RefreshInvalid));
    }

    #[tokio::test]
    async fn replay_inside_grace_window_issues_a_token_and_keeps_the_session() {
        let store = seed("refresh-seed", 90, 30);
        let clock = Arc::new(TestClock::new(t0()));
        let uc = build(store.clone(), clock.clone());
        // two parallel refreshes (or a lost response): the second replays the
        // already-consumed token a moment later
        uc.execute(cmd("refresh-seed")).await.unwrap();
        clock.advance(Duration::seconds(5));
        let out = uc.execute(cmd("refresh-seed")).await.unwrap();
        assert_eq!(out.refresh_token.expose(), "refresh-1");

        let s = store.lock().unwrap();
        assert!(!s.sessions[0].is_revoked());
        // the original rotation record is untouched: still chained to refresh-0
        let old = s
            .refresh_tokens
            .iter()
            .find(|t| t.token_hash == RefreshTokenHash::new(b"refresh-seed".to_vec()))
            .unwrap();
        assert_eq!(old.consumed_at, Some(t0()));
    }

    #[tokio::test]
    async fn replay_just_past_grace_window_kills_the_family() {
        let store = seed("refresh-seed", 90, 30);
        let clock = Arc::new(TestClock::new(t0()));
        let uc = build(store.clone(), clock.clone());
        uc.execute(cmd("refresh-seed")).await.unwrap();
        clock.advance(SessionPolicy::default().reuse_grace);
        let err = uc.execute(cmd("refresh-seed")).await.unwrap_err();
        assert!(matches!(err, UseCaseError::RefreshReuseDetected));
    }

    #[tokio::test]
    async fn unknown_token_is_invalid() {
        let store = seed("refresh-seed", 90, 30);
        let clock = Arc::new(TestClock::new(t0()));
        let err = build(store, clock)
            .execute(cmd("no-such-token"))
            .await
            .unwrap_err();
        assert!(matches!(err, UseCaseError::RefreshInvalid));
    }

    #[tokio::test]
    async fn idle_expired_token_is_invalid() {
        let store = seed("refresh-seed", 90, 30);
        // 31 days later: past the 30-day idle window
        let clock = Arc::new(TestClock::new(t0() + Duration::days(31)));
        let err = build(store, clock)
            .execute(cmd("refresh-seed"))
            .await
            .unwrap_err();
        assert!(matches!(err, UseCaseError::RefreshInvalid));
    }

    #[tokio::test]
    async fn past_absolute_cap_is_invalid() {
        // idle window long, but the absolute cap is only 1 day
        let store = seed("refresh-seed", 1, 30);
        let clock = Arc::new(TestClock::new(t0() + Duration::days(2)));
        let err = build(store, clock)
            .execute(cmd("refresh-seed"))
            .await
            .unwrap_err();
        assert!(matches!(err, UseCaseError::RefreshInvalid));
    }
}

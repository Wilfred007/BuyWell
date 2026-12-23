//! The [`Session`] entity: an authentication session, i.e. a refresh-token
//! *family* opened on a successful login. Its pure state logic decides whether
//! the session may still be used — not revoked and not past its absolute cap.
//! Revocation and the absolute cap are what make a stolen refresh token
//! containable (slice B). Holds no token and no secret.

use crate::identity::value_object::SessionRevocationReason;
use chrono::{DateTime, Duration, Utc};
use kudicall_common::{SessionId, UserId};

/// One authentication session. Opened by `verify-otp`; ended by logout, by the
/// absolute cap, or by reuse detection killing the family.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    /// Unique identifier — the family id shared by every refresh token in the
    /// rotation chain.
    pub id: SessionId,
    /// The user this session authenticates.
    pub user_id: UserId,
    /// When the session was opened.
    pub created_at: DateTime<Utc>,
    /// When the session was last used to refresh (bumped on each rotation).
    pub last_used_at: DateTime<Utc>,
    /// The hard cap: at and after this instant the session is inactive regardless
    /// of activity, forcing re-authentication.
    pub absolute_expires_at: DateTime<Utc>,
    /// When the session was revoked, if it has been.
    pub revoked_at: Option<DateTime<Utc>>,
    /// Why the session was revoked, if it has been.
    pub revoked_reason: Option<SessionRevocationReason>,
    /// The device's user-agent at login, for the audit trail (optional).
    pub user_agent: Option<String>,
    /// The device's IP at login, for the audit trail (optional).
    pub ip: Option<String>,
}

impl Session {
    /// Open a fresh session: unrevoked, `last_used_at == created_at == now`, with
    /// the absolute cap `now + absolute_ttl`. `now` comes from the caller's
    /// injected `Clock`.
    pub fn open(
        id: SessionId,
        user_id: UserId,
        now: DateTime<Utc>,
        absolute_ttl: Duration,
        user_agent: Option<String>,
        ip: Option<String>,
    ) -> Self {
        Self {
            id,
            user_id,
            created_at: now,
            last_used_at: now,
            absolute_expires_at: now + absolute_ttl,
            revoked_at: None,
            revoked_reason: None,
            user_agent,
            ip,
        }
    }

    /// Whether the session has been revoked.
    pub fn is_revoked(&self) -> bool {
        self.revoked_at.is_some()
    }

    /// Whether the session may still be used at `now`: not revoked and not past
    /// its absolute cap.
    pub fn is_active(&self, now: DateTime<Utc>) -> bool {
        !self.is_revoked() && now < self.absolute_expires_at
    }

    /// Revoke the session at `now` with `reason`. Idempotent in effect: the first
    /// revocation wins; callers should only revoke an unrevoked session, but a
    /// second call simply overwrites with the later reason.
    pub fn revoke(&mut self, reason: SessionRevocationReason, now: DateTime<Utc>) {
        self.revoked_at = Some(now);
        self.revoked_reason = Some(reason);
    }

    /// Record that the session was just used to refresh. Bumps `last_used_at`
    /// only — it does **not** extend the absolute cap.
    pub fn touch(&mut self, now: DateTime<Utc>) {
        self.last_used_at = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::SessionRevocationReason;
    use chrono::{Duration, TimeZone};
    use kudicall_common::{SessionId, UserId};
    use proptest::prelude::*;

    fn t0() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn session(now: DateTime<Utc>, cap_days: i64) -> Session {
        Session::open(
            SessionId::generate(),
            UserId::generate(),
            now,
            Duration::days(cap_days),
            None,
            None,
        )
    }

    #[test]
    fn fresh_session_is_active_until_the_absolute_cap() {
        let s = session(t0(), 90);
        assert!(s.is_active(t0()));
        assert!(s.is_active(t0() + Duration::days(89)));
        // at and after the cap it is inactive
        assert!(!s.is_active(t0() + Duration::days(90)));
        assert_eq!(s.absolute_expires_at, t0() + Duration::days(90));
        assert!(!s.is_revoked());
    }

    #[test]
    fn revoke_marks_it_inactive_immediately() {
        let mut s = session(t0(), 90);
        s.revoke(SessionRevocationReason::Logout, t0() + Duration::hours(1));
        assert!(s.is_revoked());
        assert_eq!(s.revoked_at, Some(t0() + Duration::hours(1)));
        assert_eq!(s.revoked_reason, Some(SessionRevocationReason::Logout));
        // revoked overrides the not-yet-expired window
        assert!(!s.is_active(t0() + Duration::hours(2)));
    }

    #[test]
    fn touch_bumps_last_used_only() {
        let mut s = session(t0(), 90);
        s.touch(t0() + Duration::days(5));
        assert_eq!(s.last_used_at, t0() + Duration::days(5));
        // touch does not extend the absolute cap
        assert_eq!(s.absolute_expires_at, t0() + Duration::days(90));
    }

    proptest! {
        #[test]
        fn revoked_session_is_never_active(offset_secs in -1_000_000i64..10_000_000) {
            let mut s = session(t0(), 90);
            s.revoke(SessionRevocationReason::ReuseDetected, t0());
            prop_assert!(!s.is_active(t0() + Duration::seconds(offset_secs)));
        }

        #[test]
        fn past_absolute_cap_is_never_active(extra_secs in 0i64..10_000_000) {
            let s = session(t0(), 90);
            let cap = s.absolute_expires_at;
            prop_assert!(!s.is_active(cap + Duration::seconds(extra_secs)));
        }
    }
}

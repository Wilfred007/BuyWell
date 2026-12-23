//! The [`AdminSession`] entity: an admin authentication session (a refresh-token
//! family), opened on a successful second-factor OTP verify. Same pure state
//! logic as the user [`Session`](crate::identity::Session) — not-revoked and
//! not-past-the-absolute-cap — but keyed by admin. Isolated from the user
//! session per the admin-auth spec (parallel stack). Holds no token/secret.

use crate::identity::value_object::SessionRevocationReason;
use chrono::{DateTime, Duration, Utc};
use kudicall_common::{AdminId, SessionId};

/// One admin authentication session. Opened by admin verify-otp; ended by
/// logout, the absolute cap, or reuse detection (later sub-slice).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdminSession {
    /// Unique identifier — the family id shared by the rotation chain.
    pub id: SessionId,
    /// The admin this session authenticates.
    pub admin_id: AdminId,
    /// When the session was opened.
    pub created_at: DateTime<Utc>,
    /// When it was last used to refresh (bumped on each rotation).
    pub last_used_at: DateTime<Utc>,
    /// The hard cap: at/after this instant the session is inactive regardless of
    /// activity, forcing re-authentication.
    pub absolute_expires_at: DateTime<Utc>,
    /// When the session was revoked, if it has been.
    pub revoked_at: Option<DateTime<Utc>>,
    /// Why the session was revoked, if it has been.
    pub revoked_reason: Option<SessionRevocationReason>,
    /// The device's user-agent at login (optional, audit).
    pub user_agent: Option<String>,
    /// The device's IP at login (optional, audit).
    pub ip: Option<String>,
}

impl AdminSession {
    /// Open a fresh session: unrevoked, `last_used_at == created_at == now`, cap
    /// `now + absolute_ttl`.
    pub fn open(
        id: SessionId,
        admin_id: AdminId,
        now: DateTime<Utc>,
        absolute_ttl: Duration,
        user_agent: Option<String>,
        ip: Option<String>,
    ) -> Self {
        Self {
            id,
            admin_id,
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

    /// Whether the session may still be used at `now`: not revoked, not past cap.
    pub fn is_active(&self, now: DateTime<Utc>) -> bool {
        !self.is_revoked() && now < self.absolute_expires_at
    }

    /// Revoke the session at `now` with `reason`.
    pub fn revoke(&mut self, reason: SessionRevocationReason, now: DateTime<Utc>) {
        self.revoked_at = Some(now);
        self.revoked_reason = Some(reason);
    }

    /// Record a refresh use. Bumps `last_used_at` only; does not extend the cap.
    pub fn touch(&mut self, now: DateTime<Utc>) {
        self.last_used_at = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::SessionRevocationReason;
    use chrono::{Duration, TimeZone};
    use kudicall_common::{AdminId, SessionId};

    fn t0() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn session(now: DateTime<Utc>) -> AdminSession {
        AdminSession::open(
            SessionId::generate(),
            AdminId::generate(),
            now,
            Duration::days(90),
            None,
            None,
        )
    }

    #[test]
    fn fresh_session_is_active_until_the_cap() {
        let s = session(t0());
        assert!(s.is_active(t0()));
        assert!(s.is_active(t0() + Duration::days(89)));
        assert!(!s.is_active(t0() + Duration::days(90)));
        assert!(!s.is_revoked());
    }

    #[test]
    fn revoke_marks_inactive_immediately() {
        let mut s = session(t0());
        s.revoke(SessionRevocationReason::Logout, t0() + Duration::hours(1));
        assert!(s.is_revoked());
        assert!(!s.is_active(t0() + Duration::hours(2)));
    }

    #[test]
    fn touch_bumps_last_used_only() {
        let mut s = session(t0());
        s.touch(t0() + Duration::days(5));
        assert_eq!(s.last_used_at, t0() + Duration::days(5));
        assert_eq!(s.absolute_expires_at, t0() + Duration::days(90));
    }
}

//! The [`SessionRevocationReason`] value object: why a session was revoked.
//! Persisted as text (mirrors [`UserRole`](crate::identity::UserRole)) so the set
//! grows without a schema change. `ReuseDetected` is the theft signal recorded
//! when an already-rotated refresh token is replayed.

/// Why an authentication session was revoked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionRevocationReason {
    /// The user logged out of this session.
    Logout,
    /// The user logged out of all their sessions.
    LogoutAll,
    /// A consumed (rotated) refresh token in this session was replayed — a
    /// token-theft signal. The whole family is revoked.
    ReuseDetected,
}

impl SessionRevocationReason {
    /// The stable text form persisted in the `revoked_reason` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            SessionRevocationReason::Logout => "logout",
            SessionRevocationReason::LogoutAll => "logout_all",
            SessionRevocationReason::ReuseDetected => "reuse_detected",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "logout" => Some(SessionRevocationReason::Logout),
            "logout_all" => Some(SessionRevocationReason::LogoutAll),
            "reuse_detected" => Some(SessionRevocationReason::ReuseDetected),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_text() {
        for r in [
            SessionRevocationReason::Logout,
            SessionRevocationReason::LogoutAll,
            SessionRevocationReason::ReuseDetected,
        ] {
            assert_eq!(SessionRevocationReason::parse(r.as_str()), Some(r));
        }
        assert_eq!(SessionRevocationReason::Logout.as_str(), "logout");
        assert_eq!(SessionRevocationReason::LogoutAll.as_str(), "logout_all");
        assert_eq!(
            SessionRevocationReason::ReuseDetected.as_str(),
            "reuse_detected"
        );
        assert_eq!(SessionRevocationReason::parse("nonsense"), None);
    }
}

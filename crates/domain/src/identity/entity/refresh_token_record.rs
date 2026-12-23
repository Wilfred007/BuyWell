//! The [`RefreshTokenRecord`] entity: one refresh token in a session's rotation
//! chain. Its pure state logic covers the token's own lifecycle — active,
//! consumed (rotated), or idle-expired. It carries only the stored *hash*, never
//! the raw token. Whether the owning session is still valid is a separate check
//! the use case performs against the [`Session`](crate::identity::Session).

use crate::identity::value_object::RefreshTokenHash;
use chrono::{DateTime, Duration, Utc};
use kudicall_common::{RefreshTokenId, SessionId};

/// One refresh token: the stored digest of a token issued to a session, with its
/// sliding idle expiry, single-use consumption marker, and the id of the token
/// that replaced it (the rotation chain, for audit and reuse detection).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshTokenRecord {
    /// Unique identifier.
    pub id: RefreshTokenId,
    /// The session (family) this token belongs to.
    pub session_id: SessionId,
    /// `HMAC-SHA256(pepper, token)` — the stored digest, never the raw token.
    pub token_hash: RefreshTokenHash,
    /// When the token was issued.
    pub created_at: DateTime<Utc>,
    /// The sliding idle expiry: at and after this instant the token is inactive.
    pub expires_at: DateTime<Utc>,
    /// When the token was consumed by a rotation, if it has been.
    pub consumed_at: Option<DateTime<Utc>>,
    /// The token that replaced this one on rotation, if any.
    pub replaced_by: Option<RefreshTokenId>,
}

impl RefreshTokenRecord {
    /// Issue a fresh token: unconsumed, no replacement, expiring `refresh_ttl`
    /// after `now`. `now` comes from the caller's injected `Clock`.
    pub fn issue(
        id: RefreshTokenId,
        session_id: SessionId,
        token_hash: RefreshTokenHash,
        now: DateTime<Utc>,
        refresh_ttl: Duration,
    ) -> Self {
        Self {
            id,
            session_id,
            token_hash,
            created_at: now,
            expires_at: now + refresh_ttl,
            consumed_at: None,
            replaced_by: None,
        }
    }

    /// Whether the token has been consumed (rotated).
    pub fn is_consumed(&self) -> bool {
        self.consumed_at.is_some()
    }

    /// Whether the token is past its idle expiry at `now`.
    pub fn is_expired(&self, now: DateTime<Utc>) -> bool {
        now >= self.expires_at
    }

    /// Whether the token itself may still be used at `now`: not consumed and not
    /// idle-expired. The caller must additionally confirm the session is active.
    pub fn is_active(&self, now: DateTime<Utc>) -> bool {
        !self.is_consumed() && !self.is_expired(now)
    }

    /// Consume the token at `now`, recording the id of its replacement. After
    /// this, `is_active` is permanently false — replaying it is the reuse signal.
    pub fn consume(&mut self, now: DateTime<Utc>, replaced_by: RefreshTokenId) {
        self.consumed_at = Some(now);
        self.replaced_by = Some(replaced_by);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};
    use kudicall_common::{RefreshTokenId, SessionId};
    use proptest::prelude::*;

    fn t0() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn record(now: DateTime<Utc>, ttl_days: i64) -> RefreshTokenRecord {
        RefreshTokenRecord::issue(
            RefreshTokenId::generate(),
            SessionId::generate(),
            RefreshTokenHash::new(vec![5; 32]),
            now,
            Duration::days(ttl_days),
        )
    }

    #[test]
    fn fresh_token_is_active_until_its_idle_expiry() {
        let r = record(t0(), 30);
        assert!(r.is_active(t0()));
        assert!(r.is_active(t0() + Duration::days(29)));
        assert!(!r.is_active(t0() + Duration::days(30))); // >= expiry
        assert_eq!(r.expires_at, t0() + Duration::days(30));
        assert!(!r.is_consumed());
    }

    #[test]
    fn consume_records_the_replacement_and_is_never_active_again() {
        let mut r = record(t0(), 30);
        let next = RefreshTokenId::generate();
        r.consume(t0() + Duration::minutes(5), next);
        assert!(r.is_consumed());
        assert_eq!(r.consumed_at, Some(t0() + Duration::minutes(5)));
        assert_eq!(r.replaced_by, Some(next));
        // consumed overrides the not-yet-expired window
        assert!(!r.is_active(t0() + Duration::minutes(6)));
    }

    proptest! {
        #[test]
        fn consumed_token_is_never_active(offset_secs in -1_000_000i64..10_000_000) {
            let mut r = record(t0(), 30);
            r.consume(t0(), RefreshTokenId::generate());
            prop_assert!(!r.is_active(t0() + Duration::seconds(offset_secs)));
        }

        #[test]
        fn expired_token_is_never_active_when_unconsumed(extra_secs in 0i64..10_000_000) {
            let r = record(t0(), 30);
            let exp = r.expires_at;
            prop_assert!(!r.is_active(exp + Duration::seconds(extra_secs)));
        }
    }
}

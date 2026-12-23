//! The [`AccessToken`] value object: a signed access token plus its expiry.
//! Produced by the [`TokenIssuer`](crate::identity::port::TokenIssuer) port;
//! the domain does not sign it, only carries it.

use chrono::{DateTime, Utc};

/// A signed, self-contained access token and the instant it expires.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccessToken {
    /// The encoded token string (a JWT). Sensitive — treat like a credential.
    pub token: String,
    /// When the token stops being valid.
    pub expires_at: DateTime<Utc>,
}

impl AccessToken {
    /// Wrap a signed token and its expiry.
    pub fn new(token: String, expires_at: DateTime<Utc>) -> Self {
        Self { token, expires_at }
    }

    /// Seconds from `now` until expiry, clamped at zero (never negative).
    pub fn expires_in_secs(&self, now: DateTime<Utc>) -> i64 {
        (self.expires_at - now).num_seconds().max(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};

    fn t0() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    #[test]
    fn expires_in_is_seconds_until_expiry_and_never_negative() {
        let tok = AccessToken::new("jwt.token.value".to_string(), t0() + Duration::hours(2));
        assert_eq!(tok.token, "jwt.token.value");
        assert_eq!(tok.expires_in_secs(t0()), 7200);
        // past expiry clamps to zero, never negative
        assert_eq!(tok.expires_in_secs(t0() + Duration::hours(3)), 0);
    }
}

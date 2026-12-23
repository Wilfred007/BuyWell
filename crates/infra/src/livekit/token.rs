//! Room-join token minting for LiveKit, backed by `livekit_api::access_token`.

use std::time::Duration;

use kudicall_domain::error::DomainError;
use livekit_api::access_token::{AccessToken, VideoGrants};

/// Validated configuration for minting LiveKit room-join tokens.
///
/// Construction validates every field so a caller cannot build an issuer
/// that would silently mint an unusable or over-privileged token later.
#[derive(Clone)]
pub struct RoomTokenIssuerConfig {
    api_key: String,
    api_secret: String,
    ttl: Duration,
}

impl std::fmt::Debug for RoomTokenIssuerConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RoomTokenIssuerConfig")
            .field("api_key", &self.api_key)
            .field("api_secret", &"<redacted>")
            .field("ttl", &self.ttl)
            .finish()
    }
}

/// The token could not be constructed because a config value was invalid.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum RoomTokenConfigError {
    /// The API key was empty.
    #[error("livekit api key must not be empty")]
    EmptyApiKey,
    /// The API secret was empty.
    #[error("livekit api secret must not be empty")]
    EmptyApiSecret,
    /// The token TTL was zero.
    #[error("livekit token ttl must be non-zero")]
    ZeroTtl,
}

impl RoomTokenIssuerConfig {
    /// Validate and construct a config. Fails closed: an empty key/secret or
    /// a zero TTL is rejected here rather than producing a token that would
    /// fail (or never expire) later.
    pub fn new(
        api_key: impl Into<String>,
        api_secret: impl Into<String>,
        ttl: Duration,
    ) -> Result<Self, RoomTokenConfigError> {
        let api_key = api_key.into();
        let api_secret = api_secret.into();
        if api_key.is_empty() {
            return Err(RoomTokenConfigError::EmptyApiKey);
        }
        if api_secret.is_empty() {
            return Err(RoomTokenConfigError::EmptyApiSecret);
        }
        if ttl.is_zero() {
            return Err(RoomTokenConfigError::ZeroTtl);
        }
        Ok(Self {
            api_key,
            api_secret,
            ttl,
        })
    }
}

/// Mints short-lived LiveKit room-join tokens.
///
/// Every token this issuer produces grants `room_join` for exactly one named
/// room and nothing else — no room-admin, room-create, or room-list grants.
/// A prior incident in this codebase minted overly broad admin grants for
/// LiveKit RoomService calls; this issuer's `mint` has no code path that can
/// produce that shape.
pub struct RoomTokenIssuer {
    config: RoomTokenIssuerConfig,
}

impl RoomTokenIssuer {
    /// Build an issuer from an already-validated config.
    pub fn new(config: RoomTokenIssuerConfig) -> Self {
        Self { config }
    }

    /// Mint a room-join token for `identity` to join `room`. The grant is
    /// scoped to exactly this room; no other room is joinable with the
    /// returned token.
    pub fn mint(&self, identity: &str, room: &str) -> Result<String, DomainError> {
        AccessToken::with_api_key(&self.config.api_key, &self.config.api_secret)
            .with_identity(identity)
            .with_name(identity)
            .with_ttl(self.config.ttl)
            .with_grants(VideoGrants {
                room_join: true,
                room: room.to_string(),
                ..Default::default()
            })
            .to_jwt()
            .map_err(|e| DomainError::Storage(format!("failed to mint livekit token: {e}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use livekit_api::access_token::TokenVerifier;

    const TEST_API_KEY: &str = "test-api-key";
    const TEST_API_SECRET: &str = "test-api-secret-not-a-real-credential";

    fn issuer(ttl: Duration) -> RoomTokenIssuer {
        RoomTokenIssuer::new(
            RoomTokenIssuerConfig::new(TEST_API_KEY, TEST_API_SECRET, ttl).unwrap(),
        )
    }

    #[test]
    fn config_rejects_empty_api_key() {
        assert_eq!(
            RoomTokenIssuerConfig::new("", TEST_API_SECRET, Duration::from_secs(60)).unwrap_err(),
            RoomTokenConfigError::EmptyApiKey
        );
    }

    #[test]
    fn config_rejects_empty_api_secret() {
        assert_eq!(
            RoomTokenIssuerConfig::new(TEST_API_KEY, "", Duration::from_secs(60)).unwrap_err(),
            RoomTokenConfigError::EmptyApiSecret
        );
    }

    #[test]
    fn config_rejects_zero_ttl() {
        assert_eq!(
            RoomTokenIssuerConfig::new(TEST_API_KEY, TEST_API_SECRET, Duration::ZERO).unwrap_err(),
            RoomTokenConfigError::ZeroTtl
        );
    }

    #[test]
    fn minted_token_grants_join_on_exactly_the_requested_room() {
        let token = issuer(Duration::from_secs(60))
            .mint("user-42", "channel-abc")
            .unwrap();

        let claims = TokenVerifier::with_api_key(TEST_API_KEY, TEST_API_SECRET)
            .verify(&token)
            .expect("token must verify against the same key/secret");

        assert_eq!(claims.sub, "user-42");
        assert_eq!(claims.iss, TEST_API_KEY);
        assert!(claims.video.room_join);
        assert_eq!(claims.video.room, "channel-abc");
        // Not admin/create/list — scoped to join only.
        assert!(!claims.video.room_admin);
        assert!(!claims.video.room_create);
        assert!(!claims.video.room_list);
    }

    #[test]
    fn minted_token_fails_verification_with_wrong_secret() {
        let token = issuer(Duration::from_secs(60))
            .mint("user-42", "channel-abc")
            .unwrap();

        let result = TokenVerifier::with_api_key(TEST_API_KEY, "wrong-secret").verify(&token);
        assert!(result.is_err());
    }

    #[test]
    fn a_longer_ttl_produces_a_later_expiry_claim() {
        // jsonwebtoken's default validation leeway (60s) makes an actual
        // sleep-past-expiry test slow and flaky; asserting the claim itself
        // scales with the configured TTL is the direct, fast check.
        let short_exp = decode_exp(&issuer(Duration::from_secs(1)).mint("u", "r").unwrap());
        let long_exp = decode_exp(&issuer(Duration::from_secs(600)).mint("u", "r").unwrap());
        assert!(long_exp > short_exp);
    }

    fn decode_exp(token: &str) -> usize {
        TokenVerifier::with_api_key(TEST_API_KEY, TEST_API_SECRET)
            .verify(token)
            .unwrap()
            .exp
    }
}

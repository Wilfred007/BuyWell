//! `HmacRefreshTokenHasher`: hashes refresh tokens with `HMAC-SHA256` under a
//! server-side pepper derived from `JWT_SECRET`
//! (`HMAC-SHA256(JWT_SECRET, "kudicall/refresh-pepper/v1")`). The label is
//! **distinct** from the OTP hasher's, so the refresh pepper is a different key
//! from both the OTP pepper and the raw signing key — a key is never reused
//! across purposes (slice-B spec). No new secret is introduced.

use hmac::{Hmac, Mac};
use kudicall_common::SecretString;
use kudicall_domain::identity::{RefreshToken, RefreshTokenHash, RefreshTokenHasher};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

/// Domain-separation label for the refresh-token pepper — distinct from the OTP
/// pepper (`"kudicall/otp-pepper/v1"`).
const PEPPER_LABEL: &[u8] = b"kudicall/refresh-pepper/v1";

/// HMAC-SHA256 refresh-token hasher with a `JWT_SECRET`-derived pepper.
pub struct HmacRefreshTokenHasher {
    pepper: Vec<u8>,
}

impl HmacRefreshTokenHasher {
    /// Derive the pepper from `JWT_SECRET` and build the hasher.
    pub fn from_jwt_secret(jwt_secret: &SecretString) -> Self {
        let mut mac = HmacSha256::new_from_slice(jwt_secret.expose_secret().as_bytes())
            .expect("HMAC accepts a key of any length");
        mac.update(PEPPER_LABEL);
        let pepper = mac.finalize().into_bytes().to_vec();
        Self { pepper }
    }
}

impl RefreshTokenHasher for HmacRefreshTokenHasher {
    fn hash(&self, token: &RefreshToken) -> RefreshTokenHash {
        let mut mac =
            HmacSha256::new_from_slice(&self.pepper).expect("HMAC accepts a key of any length");
        mac.update(token.expose().as_bytes());
        RefreshTokenHash::new(mac.finalize().into_bytes().to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::HmacOtpHasher;
    use kudicall_common::SecretString;
    use kudicall_domain::identity::{OtpCode, OtpHasher, RefreshToken};

    fn hasher() -> HmacRefreshTokenHasher {
        HmacRefreshTokenHasher::from_jwt_secret(&SecretString::new(
            "a-sufficiently-long-jwt-secret-1234",
        ))
    }

    #[test]
    fn hash_is_deterministic() {
        let h = hasher();
        let t = RefreshToken::new("some-opaque-refresh-token");
        assert_eq!(h.hash(&t), h.hash(&t));
    }

    #[test]
    fn different_tokens_hash_differently() {
        let h = hasher();
        assert_ne!(
            h.hash(&RefreshToken::new("token-a")),
            h.hash(&RefreshToken::new("token-b"))
        );
    }

    #[test]
    fn different_secret_gives_a_different_digest() {
        let h1 = hasher();
        let h2 = HmacRefreshTokenHasher::from_jwt_secret(&SecretString::new(
            "a-totally-different-secret-5678",
        ));
        let t = RefreshToken::new("token-x");
        assert_ne!(h1.hash(&t), h2.hash(&t));
    }

    #[test]
    fn refresh_pepper_differs_from_otp_pepper() {
        // Same JWT_SECRET, but the refresh hasher's label is distinct from the
        // OTP hasher's, so a token and a code that happen to share bytes must not
        // collide across the two peppers. We compare the refresh digest of "424242"
        // against the OTP digest of the same string.
        let secret = SecretString::new("a-sufficiently-long-jwt-secret-1234");
        let refresh = HmacRefreshTokenHasher::from_jwt_secret(&secret);
        let otp = HmacOtpHasher::from_jwt_secret(&secret);
        let refresh_digest = refresh.hash(&RefreshToken::new("424242")).into_bytes();
        let otp_digest = otp.hash(&OtpCode::parse("424242").unwrap()).into_bytes();
        assert_ne!(
            refresh_digest, otp_digest,
            "refresh and OTP peppers must be domain-separated"
        );
    }
}

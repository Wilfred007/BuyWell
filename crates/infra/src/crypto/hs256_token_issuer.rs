//! `Hs256TokenIssuer`: signs stateless access tokens with HS256. The algorithm
//! is pinned on encode; the signing key is a `SecretString`. TTL and `Clock`
//! are injected so expiry is deterministic under test (§10). Slice B replaces
//! this with short-lived access + rotating refresh; slice A is the stopgap.

use std::sync::Arc;

use chrono::Duration;
use jsonwebtoken::{encode, Algorithm, EncodingKey, Header};
use kudicall_common::{Clock, SecretString};
use kudicall_domain::error::DomainError;
use kudicall_domain::identity::{AccessToken, Admin, TokenIssuer, User};

use crate::crypto::claims::Claims;

/// HS256 access-token issuer.
pub struct Hs256TokenIssuer {
    key: EncodingKey,
    ttl: Duration,
    clock: Arc<dyn Clock>,
}

impl Hs256TokenIssuer {
    /// Build the issuer from the signing secret, token TTL, and a clock.
    pub fn new(secret: &SecretString, ttl: Duration, clock: Arc<dyn Clock>) -> Self {
        Self {
            key: EncodingKey::from_secret(secret.expose_secret().as_bytes()),
            ttl,
            clock,
        }
    }
}

impl TokenIssuer for Hs256TokenIssuer {
    fn issue_access(&self, user: &User) -> Result<AccessToken, DomainError> {
        let now = self.clock.now();
        let expires_at = now + self.ttl;
        let claims = Claims {
            sub: user.id.to_string(),
            role: user.role.as_str().to_string(),
            admin_role: None,
            iat: now.timestamp(),
            exp: expires_at.timestamp(),
        };
        let token = encode(&Header::new(Algorithm::HS256), &claims, &self.key)
            .map_err(|e| DomainError::Storage(format!("jwt encode failed: {e}")))?;
        Ok(AccessToken::new(token, expires_at))
    }

    fn issue_admin_access(&self, admin: &Admin) -> Result<AccessToken, DomainError> {
        let now = self.clock.now();
        let expires_at = now + self.ttl;
        // Same HS256 scheme as the user token; only the subject and role differ.
        // `role = "admin"` is what the admin gate keys off; `admin_role` is the
        // privilege level the api gate resolves to a permission set.
        let claims = Claims {
            sub: admin.id.to_string(),
            role: "admin".to_string(),
            admin_role: Some(admin.role.as_str().to_string()),
            iat: now.timestamp(),
            exp: expires_at.timestamp(),
        };
        let token = encode(&Header::new(Algorithm::HS256), &claims, &self.key)
            .map_err(|e| DomainError::Storage(format!("jwt encode failed: {e}")))?;
        Ok(AccessToken::new(token, expires_at))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use jsonwebtoken::{decode, Algorithm, DecodingKey, Validation};
    use kudicall_common::{SecretString, TestClock, UserId};
    use kudicall_domain::identity::{PhoneNumber, User};
    use std::sync::Arc;

    const SECRET: &str = "a-sufficiently-long-jwt-secret-1234";

    fn user() -> User {
        User::register(
            UserId::generate(),
            PhoneNumber::parse("+2348012345678").unwrap(),
            Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
        )
    }

    fn issuer() -> Hs256TokenIssuer {
        let clock = Arc::new(TestClock::new(Utc.timestamp_opt(1_700_000_000, 0).unwrap()));
        Hs256TokenIssuer::new(&SecretString::new(SECRET), Duration::hours(192), clock)
    }

    #[test]
    fn issues_a_token_that_verifies_under_hs256() {
        let u = user();
        let token = issuer().issue_access(&u).unwrap();

        let mut validation = Validation::new(Algorithm::HS256);
        validation.validate_exp = false; // isolate signing from wall-clock exp
        let decoded = decode::<Claims>(
            &token.token,
            &DecodingKey::from_secret(SECRET.as_bytes()),
            &validation,
        )
        .expect("token verifies under HS256");
        assert_eq!(decoded.claims.sub, u.id.to_string());
        assert_eq!(decoded.claims.role, "buyer");
    }

    #[test]
    fn issues_an_admin_token_with_role_admin() {
        use kudicall_common::AdminId;
        use kudicall_domain::identity::{Admin, AdminRole, Email, PasswordHash};

        let admin = Admin::register(
            AdminId::generate(),
            Email::parse("admin@kudicall.com").unwrap(),
            PasswordHash::new("$argon2id$v=19$stub".to_string()),
            AdminRole::SuperAdmin,
            Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
        );
        let token = issuer().issue_admin_access(&admin).unwrap();

        let mut validation = Validation::new(Algorithm::HS256);
        validation.validate_exp = false;
        let decoded = decode::<Claims>(
            &token.token,
            &DecodingKey::from_secret(SECRET.as_bytes()),
            &validation,
        )
        .expect("admin token verifies under HS256");
        assert_eq!(decoded.claims.sub, admin.id.to_string());
        assert_eq!(decoded.claims.role, "admin");
        assert_eq!(decoded.claims.admin_role.as_deref(), Some("superadmin"));
    }

    #[test]
    fn a_wrong_key_does_not_verify() {
        let token = issuer().issue_access(&user()).unwrap();
        let mut validation = Validation::new(Algorithm::HS256);
        validation.validate_exp = false;
        let result = decode::<Claims>(
            &token.token,
            &DecodingKey::from_secret(b"a-different-secret-of-good-length"),
            &validation,
        );
        assert!(result.is_err(), "a forged/mismatched key must not verify");
    }

    #[test]
    fn rs256_validation_rejects_the_hs256_token() {
        // Algorithm-confusion guard: a verifier expecting RS256 must reject our
        // HS256 token rather than accept it.
        let token = issuer().issue_access(&user()).unwrap();
        let mut validation = Validation::new(Algorithm::RS256);
        validation.validate_exp = false;
        let result = decode::<Claims>(
            &token.token,
            &DecodingKey::from_secret(SECRET.as_bytes()),
            &validation,
        );
        assert!(
            result.is_err(),
            "RS256 validation must reject an HS256 token"
        );
    }
}

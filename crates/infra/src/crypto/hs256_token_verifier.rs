//! `Hs256TokenVerifier`: verifies access tokens with HS256 pinned on decode and
//! expiry validated. The mirror of [`Hs256TokenIssuer`](crate::crypto::Hs256TokenIssuer);
//! both share [`Claims`](crate::crypto::Claims). Any failure — bad signature,
//! expiry, wrong algorithm, or unparseable claims — maps to the single opaque
//! `DomainError::InvalidAccessToken`; no `jsonwebtoken` error escapes infra.

use jsonwebtoken::{decode, Algorithm, DecodingKey, Validation};
use kudicall_common::{AdminId, SecretString, UserId};
use kudicall_domain::error::DomainError;
// `AdminAccessTokenVerifier` is referenced fully-qualified in the impl below,
// not `use`d here: both it and `AccessTokenVerifier` expose `verify(&self, &str)`,
// and importing both would make the bare `.verify()` calls in this module's
// tests ambiguous (E0034).
use kudicall_domain::identity::{
    AccessTokenVerifier, AdminRole, UserRole, VerifiedAccess, VerifiedAdminAccess,
};

use crate::crypto::claims::Claims;

/// HS256 access-token verifier.
pub struct Hs256TokenVerifier {
    key: DecodingKey,
    validation: Validation,
}

impl Hs256TokenVerifier {
    /// Build the verifier from the signing secret. Pins HS256 and validates
    /// `exp`.
    pub fn new(secret: &SecretString) -> Self {
        let mut validation = Validation::new(Algorithm::HS256);
        validation.validate_exp = true;
        Self {
            key: DecodingKey::from_secret(secret.expose_secret().as_bytes()),
            validation,
        }
    }
}

impl AccessTokenVerifier for Hs256TokenVerifier {
    fn verify(&self, token: &str) -> Result<VerifiedAccess, DomainError> {
        // Any decode failure (signature, expiry, algorithm) is opaque.
        let data = decode::<Claims>(token, &self.key, &self.validation)
            .map_err(|_| DomainError::InvalidAccessToken)?;
        let user_id = data
            .claims
            .sub
            .parse::<UserId>()
            .map_err(|_| DomainError::InvalidAccessToken)?;
        let role = UserRole::parse(&data.claims.role).ok_or(DomainError::InvalidAccessToken)?;
        Ok(VerifiedAccess { user_id, role })
    }
}

impl kudicall_domain::identity::AdminAccessTokenVerifier for Hs256TokenVerifier {
    fn verify(&self, token: &str) -> Result<VerifiedAdminAccess, DomainError> {
        // Same HS256 signature/expiry check as the user path, then the admin
        // gate: the role claim must be exactly "admin" and the subject an
        // AdminId. Any failure is the single opaque InvalidAccessToken.
        let data = decode::<Claims>(token, &self.key, &self.validation)
            .map_err(|_| DomainError::InvalidAccessToken)?;
        if data.claims.role != "admin" {
            return Err(DomainError::InvalidAccessToken);
        }
        let admin_id = data
            .claims
            .sub
            .parse::<AdminId>()
            .map_err(|_| DomainError::InvalidAccessToken)?;
        // Fail closed: a missing or unrecognised admin_role is rejected, never
        // downgraded to a least-privileged default. A token we cannot classify
        // is a token we do not trust.
        let role = data
            .claims
            .admin_role
            .as_deref()
            .and_then(AdminRole::parse)
            .ok_or(DomainError::InvalidAccessToken)?;
        Ok(VerifiedAdminAccess { admin_id, role })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crypto::Hs256TokenIssuer;
    use chrono::{Duration, TimeZone, Utc};
    use jsonwebtoken::{encode, Algorithm, EncodingKey, Header};
    use kudicall_common::{SecretString, SystemClock, TestClock, UserId};
    use kudicall_domain::identity::{PhoneNumber, TokenIssuer, User, UserRole};
    use std::sync::Arc;

    const SECRET: &str = "a-sufficiently-long-jwt-secret-1234";

    fn user(role: UserRole) -> User {
        let mut u = User::register(
            UserId::generate(),
            PhoneNumber::parse("+2348012345678").unwrap(),
            Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
        );
        u.role = role;
        u
    }

    fn verifier() -> Hs256TokenVerifier {
        Hs256TokenVerifier::new(&SecretString::new(SECRET))
    }

    /// Minimal URL-safe base64 (no padding) for hand-crafting a token header.
    fn b64url(bytes: &[u8]) -> String {
        const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let b0 = chunk[0];
            let b1 = *chunk.get(1).unwrap_or(&0);
            let b2 = *chunk.get(2).unwrap_or(&0);
            let n = ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32);
            out.push(A[((n >> 18) & 63) as usize] as char);
            out.push(A[((n >> 12) & 63) as usize] as char);
            if chunk.len() > 1 {
                out.push(A[((n >> 6) & 63) as usize] as char);
            }
            if chunk.len() > 2 {
                out.push(A[(n & 63) as usize] as char);
            }
        }
        out
    }

    #[test]
    fn round_trip_verifies_and_yields_the_principal() {
        let u = user(UserRole::Seller);
        let issuer = Hs256TokenIssuer::new(
            &SecretString::new(SECRET),
            Duration::hours(1),
            Arc::new(SystemClock),
        );
        let token = issuer.issue_access(&u).unwrap();
        let v = verifier().verify(&token.token).unwrap();
        assert_eq!(v.user_id, u.id);
        assert_eq!(v.role, UserRole::Seller);
    }

    #[test]
    fn signed_tokens_with_malformed_subjects_are_rejected() {
        let secret = SecretString::new(uuid::Uuid::new_v4().to_string());
        let verifier = Hs256TokenVerifier::new(&secret);
        let now = Utc::now().timestamp();
        for subject in [
            serde_json::json!("not-a-uuid"),
            serde_json::json!(""),
            serde_json::json!(42),
            serde_json::Value::Null,
        ] {
            let claims = serde_json::json!({
                "sub": subject, "role": "buyer", "iat": now, "exp": now + 3600
            });
            let token = encode(
                &Header::new(Algorithm::HS256),
                &claims,
                &EncodingKey::from_secret(secret.expose_secret().as_bytes()),
            )
            .unwrap();
            assert!(matches!(
                verifier.verify(&token),
                Err(DomainError::InvalidAccessToken)
            ));
        }
    }

    #[test]
    fn a_wrong_key_is_rejected() {
        let u = user(UserRole::Buyer);
        let issuer = Hs256TokenIssuer::new(
            &SecretString::new(SECRET),
            Duration::hours(1),
            Arc::new(SystemClock),
        );
        let token = issuer.issue_access(&u).unwrap();
        let other = Hs256TokenVerifier::new(&SecretString::new("a-totally-different-secret-5678"));
        assert!(matches!(
            other.verify(&token.token),
            Err(DomainError::InvalidAccessToken)
        ));
    }

    #[test]
    fn a_tampered_token_is_rejected() {
        let u = user(UserRole::Buyer);
        let issuer = Hs256TokenIssuer::new(
            &SecretString::new(SECRET),
            Duration::hours(1),
            Arc::new(SystemClock),
        );
        let mut token = issuer.issue_access(&u).unwrap().token;
        token.pop(); // corrupt the signature
        token.push(if token.ends_with('a') { 'b' } else { 'a' });
        assert!(matches!(
            verifier().verify(&token),
            Err(DomainError::InvalidAccessToken)
        ));
    }

    #[test]
    fn an_expired_token_is_rejected() {
        // issue at a clock far in the past → exp is long gone vs the real now
        let past = Arc::new(TestClock::new(Utc.timestamp_opt(1_000_000_000, 0).unwrap()));
        let issuer = Hs256TokenIssuer::new(&SecretString::new(SECRET), Duration::hours(1), past);
        let token = issuer.issue_access(&user(UserRole::Buyer)).unwrap();
        assert!(matches!(
            verifier().verify(&token.token),
            Err(DomainError::InvalidAccessToken)
        ));
    }

    #[test]
    fn an_alg_none_token_is_rejected() {
        // Hand-craft an unsigned `alg:none` token; the HS256-pinned verifier must
        // reject it rather than trust the unsigned claims.
        let header = b64url(br#"{"alg":"none","typ":"JWT"}"#);
        let payload = b64url(
            br#"{"sub":"b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809","role":"buyer","iat":0,"exp":9999999999}"#,
        );
        let token = format!("{header}.{payload}.");
        assert!(matches!(
            verifier().verify(&token),
            Err(DomainError::InvalidAccessToken)
        ));
    }

    #[test]
    fn an_admin_token_verifies_to_its_admin_id() {
        use kudicall_common::AdminId;
        use kudicall_domain::identity::{
            Admin, AdminAccessTokenVerifier, AdminRole, Email, PasswordHash,
        };

        let admin = Admin::register(
            AdminId::generate(),
            Email::parse("admin@kudicall.com").unwrap(),
            PasswordHash::new("$argon2id$v=19$stub".to_string()),
            AdminRole::SuperAdmin,
            Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
        );
        let issuer = Hs256TokenIssuer::new(
            &SecretString::new(SECRET),
            Duration::hours(1),
            Arc::new(SystemClock),
        );
        let token = issuer.issue_admin_access(&admin).unwrap();

        let v = verifier();
        let verified =
            AdminAccessTokenVerifier::verify(&v, &token.token).expect("admin token verifies");
        assert_eq!(verified.admin_id, admin.id);
    }

    #[test]
    fn a_user_token_is_not_accepted_as_an_admin_token() {
        use kudicall_domain::identity::AdminAccessTokenVerifier;

        // A perfectly valid *user* token (role=buyer) must NOT pass admin
        // verification — the role gate is what separates the two principals.
        let issuer = Hs256TokenIssuer::new(
            &SecretString::new(SECRET),
            Duration::hours(1),
            Arc::new(SystemClock),
        );
        let token = issuer.issue_access(&user(UserRole::Buyer)).unwrap();
        let v = verifier();
        assert!(matches!(
            AdminAccessTokenVerifier::verify(&v, &token.token),
            Err(DomainError::InvalidAccessToken)
        ));
    }

    #[test]
    fn an_admin_token_under_a_wrong_key_is_rejected() {
        use kudicall_common::AdminId;
        use kudicall_domain::identity::{
            Admin, AdminAccessTokenVerifier, AdminRole, Email, PasswordHash,
        };

        let admin = Admin::register(
            AdminId::generate(),
            Email::parse("admin@kudicall.com").unwrap(),
            PasswordHash::new("$argon2id$v=19$stub".to_string()),
            AdminRole::SuperAdmin,
            Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
        );
        let issuer = Hs256TokenIssuer::new(
            &SecretString::new(SECRET),
            Duration::hours(1),
            Arc::new(SystemClock),
        );
        let token = issuer.issue_admin_access(&admin).unwrap();
        let other = Hs256TokenVerifier::new(&SecretString::new("a-totally-different-secret-5678"));
        assert!(matches!(
            AdminAccessTokenVerifier::verify(&other, &token.token),
            Err(DomainError::InvalidAccessToken)
        ));
    }

    #[test]
    fn an_unknown_role_is_rejected() {
        // A correctly-signed token whose role is not a known UserRole → rejected.
        let now = Utc::now().timestamp();
        let claims = Claims {
            sub: UserId::generate().to_string(),
            role: "superadmin".to_string(),
            admin_role: None,
            iat: now,
            exp: now + 3600,
        };
        let token = encode(
            &Header::new(Algorithm::HS256),
            &claims,
            &EncodingKey::from_secret(SECRET.as_bytes()),
        )
        .unwrap();
        assert!(matches!(
            verifier().verify(&token),
            Err(DomainError::InvalidAccessToken)
        ));
    }

    #[test]
    fn an_admin_token_round_trips_its_role() {
        use kudicall_common::AdminId;
        use kudicall_domain::identity::{Admin, AdminAccessTokenVerifier, Email, PasswordHash};

        let issuer = Hs256TokenIssuer::new(
            &SecretString::new(SECRET),
            Duration::hours(1),
            Arc::new(SystemClock),
        );
        let v = verifier();
        for role in AdminRole::ALL {
            let admin = Admin::register(
                AdminId::generate(),
                Email::parse("admin@kudicall.com").unwrap(),
                PasswordHash::new("$argon2id$v=19$stub".to_string()),
                role,
                Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
            );
            let token = issuer.issue_admin_access(&admin).unwrap();
            let verified = AdminAccessTokenVerifier::verify(&v, &token.token).unwrap();
            assert_eq!(verified.admin_id, admin.id);
            assert_eq!(verified.role, role);
        }
    }

    #[test]
    fn an_admin_token_without_admin_role_is_rejected() {
        // Regression test for §3.9 invariant 7 (fail closed): a correctly-signed
        // token with role="admin" but NO admin_role claim must be rejected, not
        // downgraded to a least-privileged default.
        use kudicall_domain::identity::AdminAccessTokenVerifier;

        let now = Utc::now().timestamp();
        let claims = Claims {
            sub: AdminId::generate().to_string(),
            role: "admin".to_string(),
            admin_role: None,
            iat: now,
            exp: now + 3600,
        };
        let token = encode(
            &Header::new(Algorithm::HS256),
            &claims,
            &EncodingKey::from_secret(SECRET.as_bytes()),
        )
        .unwrap();
        assert!(matches!(
            AdminAccessTokenVerifier::verify(&verifier(), &token),
            Err(DomainError::InvalidAccessToken)
        ));
    }

    #[test]
    fn an_admin_token_with_an_unknown_admin_role_is_rejected() {
        use kudicall_domain::identity::AdminAccessTokenVerifier;

        let now = Utc::now().timestamp();
        let claims = Claims {
            sub: AdminId::generate().to_string(),
            role: "admin".to_string(),
            admin_role: Some("root".to_string()),
            iat: now,
            exp: now + 3600,
        };
        let token = encode(
            &Header::new(Algorithm::HS256),
            &claims,
            &EncodingKey::from_secret(SECRET.as_bytes()),
        )
        .unwrap();
        assert!(matches!(
            AdminAccessTokenVerifier::verify(&verifier(), &token),
            Err(DomainError::InvalidAccessToken)
        ));
    }

    #[test]
    fn a_user_token_carries_no_admin_role_key() {
        // Proves the user wire shape is unchanged: skip_serializing_if means the
        // admin_role key is entirely absent, not present-and-null.
        let issuer = Hs256TokenIssuer::new(
            &SecretString::new(SECRET),
            Duration::hours(1),
            Arc::new(SystemClock),
        );
        let token = issuer.issue_access(&user(UserRole::Buyer)).unwrap();
        let payload_b64 = token.token.split('.').nth(1).unwrap();
        let payload_bytes = base64_url_decode(payload_b64).expect("valid base64url JWT payload");
        let value: serde_json::Value = serde_json::from_slice(&payload_bytes).unwrap();
        assert!(
            value.as_object().unwrap().get("admin_role").is_none(),
            "a user token must not carry an admin_role key at all"
        );
    }

    #[test]
    fn a_legacy_shaped_user_token_still_verifies() {
        // ADR 0005 compatibility: a {sub,role,iat,exp} token with no admin_role
        // field at all (the pre-this-slice wire shape) must still verify as a
        // user token — `admin_role` deserialises via `#[serde(default)]`.
        #[derive(serde::Serialize)]
        struct LegacyClaims {
            sub: String,
            role: String,
            iat: i64,
            exp: i64,
        }
        let now = Utc::now().timestamp();
        let uid = UserId::generate();
        let legacy = LegacyClaims {
            sub: uid.to_string(),
            role: "buyer".to_string(),
            iat: now,
            exp: now + 3600,
        };
        let token = encode(
            &Header::new(Algorithm::HS256),
            &legacy,
            &EncodingKey::from_secret(SECRET.as_bytes()),
        )
        .unwrap();
        let verified = verifier().verify(&token).unwrap();
        assert_eq!(verified.user_id, uid);
        assert_eq!(verified.role, UserRole::Buyer);
    }

    /// Minimal URL-safe base64 decode (no padding), the inverse of `b64url`.
    fn base64_url_decode(s: &str) -> Option<Vec<u8>> {
        const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut val_of = [0u8; 256];
        for (i, &c) in A.iter().enumerate() {
            val_of[c as usize] = i as u8;
        }
        let mut out = Vec::new();
        let mut chunk = Vec::new();
        for &b in s.as_bytes() {
            chunk.push(val_of[b as usize]);
            if chunk.len() == 4 {
                out.push((chunk[0] << 2) | (chunk[1] >> 4));
                out.push((chunk[1] << 4) | (chunk[2] >> 2));
                out.push((chunk[2] << 6) | chunk[3]);
                chunk.clear();
            }
        }
        match chunk.len() {
            0 => {}
            2 => out.push((chunk[0] << 2) | (chunk[1] >> 4)),
            3 => {
                out.push((chunk[0] << 2) | (chunk[1] >> 4));
                out.push((chunk[1] << 4) | (chunk[2] >> 2));
            }
            _ => return None,
        }
        Some(out)
    }
}

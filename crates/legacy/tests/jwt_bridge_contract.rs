//! ADR 0005 contract: a new-stack-issued HS256 access token must verify under
//! legacy's `JwtService` and resolve to the correct `Principal`, without
//! `crates/legacy` depending on `crates/infra`/`crates/domain` (a separate
//! Cargo workspace must never depend on the new one). This file hand-encodes
//! the new-stack claim shape (`crates/infra/src/crypto/claims.rs::Claims`)
//! with `jsonwebtoken` directly instead — the one place that duplication is
//! correct, because it is proving wire-format compatibility between two
//! independent crates.

use jsonwebtoken::{encode, EncodingKey, Header};
use kudicall_backend::middleware::auth::{resolve_principal, Principal};
use kudicall_backend::services::JwtService;
use serde::Serialize;
use uuid::Uuid;

const SECRET: &str = "a-sufficiently-long-jwt-secret-1234";

/// Mirrors `crates/infra/src/crypto/claims.rs::Claims` exactly (field names,
/// optionality, `serde` behavior) without importing it.
#[derive(Serialize)]
struct NewStackClaims {
    sub: String,
    role: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    admin_role: Option<String>,
    iat: i64,
    exp: i64,
}

fn encode_new_stack_token(sub: Uuid, role: &str, admin_role: Option<&str>, exp: i64) -> String {
    let claims = NewStackClaims {
        sub: sub.to_string(),
        role: role.to_string(),
        admin_role: admin_role.map(str::to_string),
        iat: 1_700_000_000,
        exp,
    };
    encode(
        &Header::default(), // HS256, matching Hs256TokenIssuer
        &claims,
        &EncodingKey::from_secret(SECRET.as_bytes()),
    )
    .expect("encode a valid new-stack-shaped token")
}

fn jwt_service() -> JwtService {
    JwtService::new(SECRET.to_string(), 24)
}

#[test]
fn legacy_user_token_still_verifies() {
    let user_id = Uuid::new_v4();
    let token = jwt_service().generate_user_token(user_id).unwrap();
    let claims = jwt_service().validate_token(&token).unwrap().claims;
    let principal = resolve_principal(&claims, false).unwrap();
    assert!(matches!(principal, Principal::User(id) if id == user_id));
}

#[test]
fn legacy_admin_token_still_verifies() {
    let admin_id = Uuid::new_v4();
    let token = jwt_service().generate_admin_token(admin_id).unwrap();
    let claims = jwt_service().validate_token(&token).unwrap().claims;
    let principal = resolve_principal(&claims, true).unwrap();
    assert!(matches!(principal, Principal::Admin(id) if id == admin_id));
}

#[test]
fn new_stack_buyer_token_verifies_as_user() {
    let user_id = Uuid::new_v4();
    let token = encode_new_stack_token(user_id, "buyer", None, 4_000_000_000);
    let claims = jwt_service().validate_token(&token).unwrap().claims;
    let principal = resolve_principal(&claims, false).unwrap();
    assert!(matches!(principal, Principal::User(id) if id == user_id));
}

#[test]
fn new_stack_seller_token_verifies_as_user() {
    let user_id = Uuid::new_v4();
    let token = encode_new_stack_token(user_id, "seller", None, 4_000_000_000);
    let claims = jwt_service().validate_token(&token).unwrap().claims;
    let principal = resolve_principal(&claims, false).unwrap();
    assert!(matches!(principal, Principal::User(id) if id == user_id));
}

#[test]
fn new_stack_admin_token_verifies_as_admin() {
    let admin_id = Uuid::new_v4();
    let token = encode_new_stack_token(admin_id, "admin", Some("superadmin"), 4_000_000_000);
    let claims = jwt_service().validate_token(&token).unwrap().claims;
    let principal = resolve_principal(&claims, true).unwrap();
    assert!(matches!(principal, Principal::Admin(id) if id == admin_id));
}

#[test]
fn token_signed_with_wrong_secret_is_rejected() {
    let user_id = Uuid::new_v4();
    let claims = NewStackClaims {
        sub: user_id.to_string(),
        role: "buyer".to_string(),
        admin_role: None,
        iat: 1_700_000_000,
        exp: 4_000_000_000,
    };
    let token = encode(
        &Header::default(),
        &claims,
        &EncodingKey::from_secret(b"a-completely-different-secret-value"),
    )
    .unwrap();
    assert!(jwt_service().validate_token(&token).is_err());
}

#[test]
fn expired_token_is_rejected() {
    let user_id = Uuid::new_v4();
    let token = encode_new_stack_token(user_id, "buyer", None, 1_000_000_000); // long-past exp
    assert!(jwt_service().validate_token(&token).is_err());
}

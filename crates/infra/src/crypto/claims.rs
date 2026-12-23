//! The shared access-token [`Claims`], used by both
//! [`Hs256TokenIssuer`](crate::crypto::Hs256TokenIssuer) (encode) and
//! [`Hs256TokenVerifier`](crate::crypto::Hs256TokenVerifier) (decode) so the two
//! cannot drift. `sub` is the user id; `role` is the coarse role; `iat`/`exp` are
//! unix seconds.

use serde::{Deserialize, Serialize};

/// The access-token claims.
#[derive(Debug, Serialize, Deserialize)]
pub struct Claims {
    /// Subject — the user id, or the admin id on an admin token.
    pub sub: String,
    /// The principal kind/role: `"buyer"`/`"seller"` for a user, `"admin"` for
    /// an admin. Unchanged — ADR 0005's legacy bridge depends on this wire
    /// shape, and the admin gate is an exact `role == "admin"` match.
    pub role: String,
    /// The admin's privilege level, present only on admin tokens. Absent on
    /// user tokens, which is why it is optional and skipped when serialising —
    /// adding a required field would change the user token's wire shape.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admin_role: Option<String>,
    /// Issued-at, unix seconds.
    pub iat: i64,
    /// Expiry, unix seconds.
    pub exp: i64,
}

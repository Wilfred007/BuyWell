//! The [`RefreshTokenHasher`] port: computes the stored digest of a refresh
//! token. Infra holds the pepper; the domain never sees it. Authentication is an
//! indexed lookup on the digest, so there is no application-level token compare.

use crate::identity::{RefreshToken, RefreshTokenHash};

/// Hashes refresh tokens for storage and lookup.
pub trait RefreshTokenHasher: Send + Sync {
    /// Compute the stored digest `HMAC-SHA256(pepper, token)`. Deterministic:
    /// the same token always yields the same digest, so the digest can be looked
    /// up against the unique `token_hash` index.
    fn hash(&self, token: &RefreshToken) -> RefreshTokenHash;
}

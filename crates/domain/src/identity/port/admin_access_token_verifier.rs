//! The [`AdminAccessTokenVerifier`] port: checks an incoming admin bearer access
//! token and returns the trusted admin principal. The admin twin of
//! [`AccessTokenVerifier`](crate::identity::AccessTokenVerifier) — a separate
//! port so the user verification path stays untouched (parallel admin stack).
//! Pure verification: signature, expiry, the `role == "admin"` claim, and the
//! subject decode; no I/O and no session lookup. Infra holds the signing key and
//! pins the algorithm.

use crate::error::DomainError;
use crate::identity::VerifiedAdminAccess;

/// Verifies signed admin access tokens.
pub trait AdminAccessTokenVerifier: Send + Sync {
    /// Verify `token`'s signature and expiry, require the admin role, and decode
    /// the admin principal.
    ///
    /// # Errors
    /// [`DomainError::InvalidAccessToken`] for any failure — bad signature,
    /// expiry, wrong algorithm, a non-admin role, or an unparseable subject. The
    /// specific cause is never distinguished to the caller.
    fn verify(&self, token: &str) -> Result<VerifiedAdminAccess, DomainError>;
}

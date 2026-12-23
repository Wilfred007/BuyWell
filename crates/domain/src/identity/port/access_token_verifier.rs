//! The [`AccessTokenVerifier`] port: checks an incoming bearer access token and
//! returns the trusted principal. Pure verification — no I/O and no session
//! lookup (access revocation is eventual, bounded by the token TTL; slice B
//! decision #4). Infra holds the signing key and pins the algorithm.

use crate::error::DomainError;
use crate::identity::VerifiedAccess;

/// Verifies signed access tokens.
pub trait AccessTokenVerifier: Send + Sync {
    /// Verify `token`'s signature and expiry and decode its principal.
    ///
    /// # Errors
    /// [`DomainError::InvalidAccessToken`] for any failure — bad signature,
    /// expiry, wrong algorithm, or unparseable claims. The specific cause is
    /// never distinguished to the caller.
    fn verify(&self, token: &str) -> Result<VerifiedAccess, DomainError>;
}

//! The [`TokenIssuer`] port: mints a signed access token for a user or an admin.
//! Pure signing (no I/O); infra holds the signing key.

use crate::error::DomainError;
use crate::identity::{AccessToken, Admin, User};

/// Issues signed access tokens.
pub trait TokenIssuer: Send + Sync {
    /// Sign a self-contained access token for `user`.
    ///
    /// # Errors
    /// [`DomainError::Storage`] if signing fails (a configuration/library
    /// error, mapped opaquely — it is not a client-facing condition).
    fn issue_access(&self, user: &User) -> Result<AccessToken, DomainError>;

    /// Sign a self-contained access token for an admin (`role = "admin"`,
    /// `sub = admin id`). Same HS256 scheme as [`issue_access`](Self::issue_access);
    /// only the subject and role differ. Signing only — no I/O.
    ///
    /// # Errors
    /// [`DomainError::Storage`] if signing fails.
    fn issue_admin_access(&self, admin: &Admin) -> Result<AccessToken, DomainError>;
}

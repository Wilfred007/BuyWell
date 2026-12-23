//! The [`AdminRepository`] port: admin lookup and lifecycle writes. The
//! transactional verify path (challenge + session) uses a unit-of-work in a
//! later sub-slice; this port covers the non-transactional reads/writes.

use crate::error::DomainError;
use crate::identity::{Admin, Email};

/// Persists and reads `Admin` aggregates.
#[async_trait::async_trait]
pub trait AdminRepository: Send + Sync {
    /// Find an active-or-inactive admin by normalised email, or `None`.
    async fn find_by_email(&self, email: &Email) -> Result<Option<Admin>, DomainError>;

    /// Persist an admin's mutable auth state (`failed_attempts`, `locked_until`,
    /// `updated_at`) after a login attempt.
    async fn save_auth_state(&self, admin: &Admin) -> Result<(), DomainError>;

    /// Insert a new admin. Used by the boot-time bootstrap (Adm-c). Returns
    /// [`DomainError::Storage`] if the email already exists.
    async fn insert(&self, admin: &Admin) -> Result<(), DomainError>;

    /// Whether any admin exists — the bootstrap uses this to seed exactly once.
    async fn any_exists(&self) -> Result<bool, DomainError>;
}

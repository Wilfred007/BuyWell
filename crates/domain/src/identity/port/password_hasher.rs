//! The [`PasswordHasher`] port: hashes and constant-time-verifies admin
//! passwords. Infra holds the Argon2 parameters; the domain never sees them.

use crate::identity::{PasswordHash, PlaintextPassword};

/// Hashes a plaintext password and verifies a candidate against a stored hash.
pub trait PasswordHasher: Send + Sync {
    /// Hash `password` into an Argon2id PHC string (infra picks the params and
    /// a per-hash random salt). Takes the strength-validated [`PlaintextPassword`]
    /// because this sets a password (registration/bootstrap).
    fn hash(&self, password: &PlaintextPassword) -> PasswordHash;

    /// Constant-time check that the raw `candidate` matches `hash`. Takes a
    /// `&str` (not a [`PlaintextPassword`]) because a login verifies an
    /// arbitrary submitted string, not a strength-valid one. A malformed stored
    /// hash returns `false` (never a panic). Never `==` on the digest (§2.3).
    fn verify(&self, candidate: &str, hash: &PasswordHash) -> bool;
}

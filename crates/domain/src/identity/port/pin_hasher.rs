//! The [`PinHasher`] port: hashes and constant-time-verifies transaction PINs.
//! Infra holds the Argon2 parameters. Kept separate from
//! [`PasswordHasher`](super::PasswordHasher) because that port takes a
//! strength-validated 12+ character password, which a six-digit PIN can never be.

use crate::identity::{PasswordHash, TransactionPin};

/// Hashes a PIN and verifies a candidate against a stored digest.
pub trait PinHasher: Send + Sync {
    /// Hash `pin` into an Argon2id PHC string with a per-hash random salt.
    fn hash(&self, pin: &TransactionPin) -> PasswordHash;

    /// Constant-time check that `candidate` matches `hash`. A malformed stored
    /// hash returns `false` (never a panic). Must verify digests written by the
    /// legacy system, which are standard Argon2 PHC strings.
    fn verify(&self, candidate: &TransactionPin, hash: &PasswordHash) -> bool;
}

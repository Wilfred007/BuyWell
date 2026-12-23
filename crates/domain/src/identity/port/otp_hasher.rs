//! The [`OtpHasher`] port: code generation and constant-time hashing/verify.
//! Infra holds the CSPRNG and the HMAC pepper; the domain never sees either.

use crate::identity::{OtpCode, OtpCodeHash};

/// Generates codes and hashes/verifies them in constant time.
pub trait OtpHasher: Send + Sync {
    /// Generate a fresh random six-digit code (infra uses a CSPRNG).
    fn generate(&self) -> OtpCode;

    /// Compute the stored digest `HMAC-SHA256(pepper, code)`.
    fn hash(&self, code: &OtpCode) -> OtpCodeHash;

    /// Constant-time check that `code` hashes to `hash`. Never `==` on the
    /// digest; the infra impl uses `verify_slice`.
    fn verify(&self, code: &OtpCode, hash: &OtpCodeHash) -> bool;
}

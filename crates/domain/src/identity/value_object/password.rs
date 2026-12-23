//! The [`PlaintextPassword`] (a validated, redacted plaintext admin password)
//! and [`PasswordHash`] (the opaque Argon2 PHC digest) value objects. The
//! plaintext redacts itself in `Debug` so it never reaches a log; the actual
//! hashing/verification is a port in infra (Argon2 lives there), not here.

use crate::error::DomainError;
use std::fmt;

/// The minimum admin password length.
const MIN_LEN: usize = 12;
/// The maximum admin password length (bounds Argon2 work / DoS).
const MAX_LEN: usize = 128;

/// A plaintext admin password, length-validated at construction. Construct only
/// through [`PlaintextPassword::parse`]; `Debug` is redacted so it cannot leak.
#[derive(Clone, PartialEq, Eq)]
pub struct PlaintextPassword(String);

impl PlaintextPassword {
    /// Parse and validate a raw password: between 12 and 128 characters.
    ///
    /// # Errors
    /// [`DomainError::WeakPassword`] if the length is outside `12..=128`.
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let len = raw.chars().count();
        if (MIN_LEN..=MAX_LEN).contains(&len) {
            Ok(Self(raw.to_owned()))
        } else {
            Err(DomainError::WeakPassword)
        }
    }

    /// The plaintext, for the infra hasher only. Handle with care — never log
    /// it, never persist it.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for PlaintextPassword {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PlaintextPassword([REDACTED])")
    }
}

/// The stored password digest — an opaque Argon2id PHC string produced by the
/// infra hasher. The domain neither computes nor interprets it; it only carries
/// it between the app and the repository.
#[derive(Clone, PartialEq, Eq)]
pub struct PasswordHash(String);

impl PasswordHash {
    /// Wrap an Argon2 PHC string.
    pub fn new(phc: String) -> Self {
        Self(phc)
    }

    /// Borrow the PHC string (e.g. to bind into a `text` column, or to hand to
    /// the verifier).
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Consume and return the owned PHC string.
    pub fn into_string(self) -> String {
        self.0
    }
}

impl fmt::Debug for PasswordHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PasswordHash([REDACTED])")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_passwords_within_bounds() {
        let p = PlaintextPassword::parse("correcthorse1").unwrap(); // 13 chars
        assert_eq!(p.expose(), "correcthorse1");
    }

    #[test]
    fn rejects_too_short_and_too_long() {
        assert_eq!(
            PlaintextPassword::parse("short"),
            Err(DomainError::WeakPassword)
        );
        let long = "a".repeat(129);
        assert_eq!(
            PlaintextPassword::parse(&long),
            Err(DomainError::WeakPassword)
        );
    }

    #[test]
    fn plaintext_debug_does_not_leak() {
        let p = PlaintextPassword::parse("supersecretpw1").unwrap();
        assert!(!format!("{p:?}").contains("supersecretpw1"));
    }

    #[test]
    fn password_hash_wraps_and_redacts() {
        let h = PasswordHash::new("$argon2id$v=19$...".to_string());
        assert_eq!(h.as_str(), "$argon2id$v=19$...");
        assert!(!format!("{h:?}").contains("argon2id"));
        assert_eq!(h.into_string(), "$argon2id$v=19$...".to_string());
    }
}

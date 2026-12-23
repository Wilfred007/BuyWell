//! Secret values that must never leak into logs, errors, or serialised output.
//!
//! [`SecretString`] wraps a secret (JWT signing key, provider API key, database
//! password) so that `Debug` renders a fixed redaction and the inner value is
//! reachable only through [`SecretString::expose_secret`] — a call that stands
//! out in review. There is deliberately no `Display`, no
//! `Serialize`, and no `Deref`.
//!
//! The inner string is also zeroized on drop (via `zeroize`), so a dropped
//! secret does not linger in a freed heap page, a core dump, or swap. This is
//! defense-in-depth: redaction stops the value reaching a log, zeroization
//! stops it outliving its owner in memory.
//!
//! [`SecretString::validated`] is the fail-fast gate: a secret that is missing,
//! too short, or a recognisable placeholder is rejected rather than silently
//! defaulted. This is what stops a build from ever booting with
//! `super_secret_key_change_in_production` as its JWT secret.

use std::fmt;
use zeroize::{Zeroize, ZeroizeOnDrop};

/// The minimum length any secret must have to be accepted. Short "secrets" are
/// almost always test stubs, and a short signing key is trivially brute-forced.
pub const MIN_SECRET_LEN: usize = 16;

/// Case-insensitive substrings that mark a value as a placeholder rather than a
/// real secret. A value containing any of these is rejected at boot.
/// Extend this list as new stubs are found; never remove one.
pub const PLACEHOLDER_MARKERS: &[&str] = &[
    "change_in_production",
    "your_",
    "replace_with",
    "devkey",
    "devsecret",
    "sk_test_your",
    "changeme",
    "example",
];

/// A secret string that redacts itself in `Debug` output, is never displayed
/// or serialised, and zeroizes its bytes on drop.
#[derive(Clone, Zeroize, ZeroizeOnDrop)]
pub struct SecretString(String);

impl SecretString {
    /// Wrap a value as a secret without validating it. Prefer
    /// [`validated`](SecretString::validated) for values that come from
    /// configuration.
    pub fn new(secret: impl Into<String>) -> Self {
        Self(secret.into())
    }

    /// Validate a raw configuration value and wrap it, failing fast if it is
    /// too short or looks like a placeholder.
    ///
    /// `name` is the setting's name (e.g. `"JWT_SECRET"`); it appears in the
    /// error so operators can see *which* secret is wrong. The secret value
    /// itself never appears in the error.
    ///
    /// # Errors
    ///
    /// - [`SecretError::TooShort`] if shorter than [`MIN_SECRET_LEN`].
    /// - [`SecretError::Placeholder`] if it contains a [`PLACEHOLDER_MARKERS`]
    ///   substring (case-insensitive).
    pub fn validated(name: &str, raw: impl Into<String>) -> Result<Self, SecretError> {
        Self::validated_with_min(name, raw, MIN_SECRET_LEN)
    }

    /// Validate a raw configuration value against a caller-chosen minimum
    /// length, failing fast if it is too short or looks like a placeholder.
    ///
    /// [`MIN_SECRET_LEN`] assumes a high-entropy signing/API secret. Some
    /// provider-issued values are not that: a LiveKit API *key* (as opposed
    /// to its paired API *secret*) is a short public identifier, not a
    /// brute-forceable credential, and real values can be shorter than
    /// [`MIN_SECRET_LEN`]. Use this to give such a value its own floor
    /// instead of forcing every config secret through the same one.
    ///
    /// # Errors
    ///
    /// - [`SecretError::TooShort`] if shorter than `min_len`.
    /// - [`SecretError::Placeholder`] if it contains a [`PLACEHOLDER_MARKERS`]
    ///   substring (case-insensitive).
    pub fn validated_with_min(
        name: &str,
        raw: impl Into<String>,
        min_len: usize,
    ) -> Result<Self, SecretError> {
        let raw = raw.into();
        if raw.len() < min_len {
            return Err(SecretError::TooShort {
                name: name.to_owned(),
                len: raw.len(),
                min: min_len,
            });
        }
        let lowered = raw.to_lowercase();
        if PLACEHOLDER_MARKERS
            .iter()
            .any(|marker| lowered.contains(marker))
        {
            return Err(SecretError::Placeholder {
                name: name.to_owned(),
            });
        }
        Ok(Self(raw))
    }

    /// Borrow the underlying secret. Every call is a deliberate exposure point —
    /// keep them few and close to where the secret is actually used.
    pub fn expose_secret(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretString([REDACTED])")
    }
}

impl From<String> for SecretString {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for SecretString {
    fn from(value: &str) -> Self {
        Self(value.to_owned())
    }
}

/// Why a configuration secret was rejected. Carries the secret's *name*, never
/// its value.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SecretError {
    /// The secret was shorter than [`MIN_SECRET_LEN`].
    #[error("{name} is too short: {len} characters, need at least {min}")]
    TooShort {
        /// The setting name, e.g. `"JWT_SECRET"`.
        name: String,
        /// The rejected value's length.
        len: usize,
        /// The minimum required length.
        min: usize,
    },

    /// The secret contained a placeholder marker and is not a real secret.
    #[error("{name} looks like a placeholder, not a real secret")]
    Placeholder {
        /// The setting name, e.g. `"JWT_SECRET"`.
        name: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_is_redacted_and_hides_the_value() {
        let secret = SecretString::new("hunter2-super-secret-value");
        let rendered = format!("{secret:?}");
        assert!(
            !rendered.contains("hunter2"),
            "debug leaked the secret: {rendered}"
        );
        assert_eq!(rendered, "SecretString([REDACTED])");
    }

    #[test]
    fn expose_secret_returns_the_inner_value() {
        let secret = SecretString::new("a-real-looking-secret-1234");
        assert_eq!(secret.expose_secret(), "a-real-looking-secret-1234");
    }

    #[test]
    fn validated_accepts_a_real_secret() {
        let secret =
            SecretString::validated("JWT_SECRET", "s3cr3t-value-of-decent-length").unwrap();
        assert_eq!(secret.expose_secret(), "s3cr3t-value-of-decent-length");
    }

    #[test]
    fn validated_rejects_a_short_secret() {
        let err = SecretString::validated("JWT_SECRET", "short").unwrap_err();
        assert_eq!(
            err,
            SecretError::TooShort {
                name: "JWT_SECRET".to_owned(),
                len: 5,
                min: MIN_SECRET_LEN,
            }
        );
    }

    #[test]
    fn validated_rejects_known_placeholders() {
        // These are the actual defaults found in the legacy config.
        for value in [
            "super_secret_key_change_in_production",
            "sk_test_your_paystack_secret_key",
            "your_api_key_here_padded_out",
            "REPLACE_WITH_A_REAL_SECRET",
            "devsecret-devsecret-devsecret",
            "changeme-changeme-changeme",
        ] {
            let err = SecretString::validated("SOME_SECRET", value).unwrap_err();
            assert_eq!(
                err,
                SecretError::Placeholder {
                    name: "SOME_SECRET".to_owned()
                },
                "should have rejected placeholder: {value}"
            );
        }
    }

    #[test]
    fn validated_error_never_contains_the_secret_value() {
        let value = "your_api_key_that_is_long_enough";
        let err = SecretString::validated("PAYSTACK_SECRET_KEY", value).unwrap_err();
        assert!(!err.to_string().contains(value));
    }

    #[test]
    fn secret_string_is_zeroize_on_drop() {
        // Compile-time proof the scrub-on-drop guarantee is wired: this only
        // builds if `SecretString: ZeroizeOnDrop`. Observing the freed bytes
        // directly would be undefined behaviour, so the trait bound is the
        // strongest assertion available.
        fn assert_zeroize_on_drop<T: ZeroizeOnDrop>() {}
        assert_zeroize_on_drop::<SecretString>();
    }
}

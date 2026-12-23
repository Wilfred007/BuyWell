//! The [`OtpCode`] (a six-digit numeric code) and [`OtpCodeHash`] (the stored
//! HMAC digest of a code) value objects. `OtpCode` redacts itself in `Debug` so
//! a code never reaches a log; the actual hashing/verification is a port in
//! infra (the pepper lives there), not here.

use crate::error::DomainError;
use std::fmt;

/// A one-time-password code: exactly six numeric ASCII digits. Construct only
/// through [`OtpCode::parse`]; `Debug` is redacted so the code cannot leak.
#[derive(Clone, PartialEq, Eq)]
pub struct OtpCode(String);

impl OtpCode {
    /// Parse and validate a raw string as a six-digit numeric code.
    ///
    /// # Errors
    /// [`DomainError::InvalidOtpFormat`] if it is not exactly six ASCII digits.
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        if raw.len() == 6 && raw.bytes().all(|b| b.is_ascii_digit()) {
            Ok(Self(raw.to_owned()))
        } else {
            Err(DomainError::InvalidOtpFormat)
        }
    }

    /// The six-digit code as a string. Handle with care — do not log it.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for OtpCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("OtpCode([REDACTED])")
    }
}

/// The stored digest of an OTP code — the raw bytes of `HMAC-SHA256(pepper,
/// code)` computed by the infra hasher. Opaque: the domain neither computes nor
/// interprets it, it only carries it between the app and the repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtpCodeHash(Vec<u8>);

impl OtpCodeHash {
    /// Wrap raw digest bytes.
    pub fn new(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }

    /// Borrow the raw digest bytes (e.g. to bind into a `bytea` column).
    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    /// Consume and return the owned digest bytes.
    pub fn into_bytes(self) -> Vec<u8> {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_exactly_six_digits() {
        let c = OtpCode::parse("012345").unwrap();
        assert_eq!(c.as_str(), "012345");
    }

    #[test]
    fn rejects_wrong_length_or_non_digits() {
        for bad in ["12345", "1234567", "12345a", "", "abcdef"] {
            assert_eq!(
                OtpCode::parse(bad),
                Err(DomainError::InvalidOtpFormat),
                "should reject {bad:?}"
            );
        }
    }

    #[test]
    fn debug_does_not_leak_the_code() {
        let c = OtpCode::parse("654321").unwrap();
        let rendered = format!("{c:?}");
        assert!(
            !rendered.contains("654321"),
            "debug leaked the code: {rendered}"
        );
    }

    #[test]
    fn otp_code_hash_wraps_and_exposes_bytes() {
        let h = OtpCodeHash::new(vec![1, 2, 3, 4]);
        assert_eq!(h.as_bytes(), &[1, 2, 3, 4]);
        assert_eq!(h.into_bytes(), vec![1, 2, 3, 4]);
    }
}

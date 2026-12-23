//! The [`RefreshToken`] (raw opaque secret) and [`RefreshTokenHash`] (its stored
//! HMAC digest) value objects. `RefreshToken` redacts itself in `Debug` so a
//! token never reaches a log; the domain neither generates nor hashes it —
//! generation and hashing are infra ports (the CSPRNG and pepper live there).

use std::fmt;

/// A raw refresh-token secret: a high-entropy opaque string. The infra generator
/// produces it; the client presents it back on `/refresh` and `/logout`. Treat
/// it like a credential — `Debug` is redacted and it is never logged or
/// serialised by the domain.
#[derive(Clone, PartialEq, Eq)]
pub struct RefreshToken(String);

impl RefreshToken {
    /// Wrap a raw token string (from the infra generator, or a client request).
    pub fn new(raw: impl Into<String>) -> Self {
        Self(raw.into())
    }

    /// Borrow the raw token — a deliberate exposure point, e.g. to hash it or to
    /// return it once to its owner. Keep such calls few.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for RefreshToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("RefreshToken([REDACTED])")
    }
}

/// The stored digest of a refresh token — the raw bytes of
/// `HMAC-SHA256(pepper, token)` computed by the infra hasher. Opaque: the domain
/// carries it between the app and the repository but never computes or interprets
/// it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefreshTokenHash(Vec<u8>);

impl RefreshTokenHash {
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
    fn exposes_the_raw_value() {
        let t = RefreshToken::new("abc123def456");
        assert_eq!(t.expose(), "abc123def456");
    }

    #[test]
    fn debug_does_not_leak_the_token() {
        let t = RefreshToken::new("super-secret-refresh-token");
        let rendered = format!("{t:?}");
        assert!(
            !rendered.contains("super-secret-refresh-token"),
            "debug leaked the token: {rendered}"
        );
    }

    #[test]
    fn hash_wraps_and_exposes_bytes() {
        let h = RefreshTokenHash::new(vec![1, 2, 3, 4]);
        assert_eq!(h.as_bytes(), &[1, 2, 3, 4]);
        assert_eq!(h.into_bytes(), vec![1, 2, 3, 4]);
    }
}

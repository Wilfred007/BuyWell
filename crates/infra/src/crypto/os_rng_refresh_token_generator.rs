//! `OsRngRefreshTokenGenerator`: mints 256-bit opaque refresh tokens from the OS
//! CSPRNG (`OsRng`), hex-encoded to 64 characters. Two `u128` draws give 256 bits
//! with no extra dependency (no `base64`/`hex` crate). At 256 bits the token is
//! unguessable, which is why storage can rely on a plain indexed hash lookup.

use kudicall_domain::identity::{RefreshToken, RefreshTokenGenerator};
use rand::{rngs::OsRng, Rng};

/// CSPRNG-backed refresh-token generator.
#[derive(Default)]
pub struct OsRngRefreshTokenGenerator;

impl OsRngRefreshTokenGenerator {
    /// Build a generator.
    pub fn new() -> Self {
        Self
    }
}

impl RefreshTokenGenerator for OsRngRefreshTokenGenerator {
    fn generate(&self) -> RefreshToken {
        // 128 + 128 = 256 bits of CSPRNG output, hex-encoded (32 + 32 chars).
        let hi: u128 = OsRng.gen();
        let lo: u128 = OsRng.gen();
        RefreshToken::new(format!("{hi:032x}{lo:032x}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn tokens_are_64_hex_chars() {
        let g = OsRngRefreshTokenGenerator::new();
        let t = g.generate();
        let s = t.expose();
        assert_eq!(s.len(), 64, "256 bits → 64 hex chars");
        assert!(s.bytes().all(|b| b.is_ascii_hexdigit()));
    }

    #[test]
    fn tokens_are_unique_across_many_draws() {
        let g = OsRngRefreshTokenGenerator::new();
        let mut seen = HashSet::new();
        for _ in 0..1000 {
            assert!(seen.insert(g.generate().expose().to_string()), "collision");
        }
    }
}

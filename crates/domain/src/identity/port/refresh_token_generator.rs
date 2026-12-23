//! The [`RefreshTokenGenerator`] port: mints a fresh high-entropy refresh token.
//! Nondeterministic (infra holds the CSPRNG), so it is injected like the
//! `Clock` — a fake in tests yields deterministic tokens.

use crate::identity::RefreshToken;

/// Generates opaque refresh-token secrets.
pub trait RefreshTokenGenerator: Send + Sync {
    /// Produce a fresh, unguessable refresh token (infra uses a CSPRNG, ≥256 bits).
    fn generate(&self) -> RefreshToken;
}

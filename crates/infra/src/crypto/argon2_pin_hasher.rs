//! `Argon2PinHasher`: the [`PinHasher`] adapter. Hashes a transaction PIN with
//! Argon2id (fresh random salt, default RustCrypto params) into a PHC string.
//! The legacy system used `Argon2::default()` too, so its stored digests verify
//! here unchanged. A malformed stored hash verifies as `false`, never a panic.

use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{
    PasswordHash as Phc, PasswordHasher as _, PasswordVerifier as _, SaltString,
};
use argon2::Argon2;
use kudicall_domain::identity::{PasswordHash, PinHasher, TransactionPin};

/// Argon2id PIN hasher/verifier.
pub struct Argon2PinHasher {
    argon2: Argon2<'static>,
}

impl Argon2PinHasher {
    /// Build the hasher with the default Argon2id parameters.
    pub fn new() -> Self {
        Self {
            argon2: Argon2::default(),
        }
    }
}

impl Default for Argon2PinHasher {
    fn default() -> Self {
        Self::new()
    }
}

impl PinHasher for Argon2PinHasher {
    fn hash(&self, pin: &TransactionPin) -> PasswordHash {
        let salt = SaltString::generate(&mut OsRng);
        // SAFETY: default params, a fresh valid salt and a 6-byte digit input
        // cannot fail; the port is infallible by contract.
        let phc = self
            .argon2
            .hash_password(pin.expose().as_bytes(), &salt)
            .expect("argon2 default params + fresh salt never fail for a short digit string")
            .to_string();
        PasswordHash::new(phc)
    }

    fn verify(&self, candidate: &TransactionPin, hash: &PasswordHash) -> bool {
        // A corrupt or non-PHC stored hash must verify false so one bad row
        // cannot break the verify path.
        let Ok(parsed) = Phc::new(hash.as_str()) else {
            return false;
        };
        // Constant-time comparison lives inside argon2's verify_password.
        self.argon2
            .verify_password(candidate.expose().as_bytes(), &parsed)
            .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pin(raw: &str) -> TransactionPin {
        TransactionPin::parse_candidate(raw).unwrap()
    }

    #[test]
    fn round_trips_and_rejects_a_different_pin() {
        let hasher = Argon2PinHasher::new();
        let hash = hasher.hash(&pin("123456"));
        assert!(hasher.verify(&pin("123456"), &hash));
        assert!(!hasher.verify(&pin("654321"), &hash));
    }

    #[test]
    fn each_hash_gets_its_own_salt() {
        let hasher = Argon2PinHasher::new();
        assert_ne!(
            hasher.hash(&pin("123456")).as_str(),
            hasher.hash(&pin("123456")).as_str()
        );
    }

    #[test]
    fn a_malformed_stored_hash_is_false_not_a_panic() {
        let hasher = Argon2PinHasher::new();
        assert!(!hasher.verify(&pin("123456"), &PasswordHash::new("not-a-phc".to_string())));
    }

    /// A digest produced exactly as legacy did (`Argon2::default()` over the raw
    /// digits, random salt) must verify, or existing users' PINs stop working.
    #[test]
    fn verifies_a_digest_written_the_way_legacy_wrote_it() {
        let salt = SaltString::generate(&mut OsRng);
        let legacy = Argon2::default()
            .hash_password(b"4321", &salt)
            .unwrap()
            .to_string();
        assert!(Argon2PinHasher::new().verify(&pin("4321"), &PasswordHash::new(legacy)));
    }
}

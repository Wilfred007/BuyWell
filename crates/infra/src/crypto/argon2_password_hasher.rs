//! `Argon2PasswordHasher`: the [`PasswordHasher`] adapter. Hashes admin
//! passwords with Argon2id (a fresh random salt per hash, default RustCrypto
//! params) into a PHC string, and constant-time-verifies a candidate against a
//! stored PHC string. A malformed stored hash verifies as `false` — never a
//! panic — so a corrupt row cannot take down the login path.

use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{
    PasswordHash as Phc, PasswordHasher as _, PasswordVerifier as _, SaltString,
};
use argon2::Argon2;
use kudicall_domain::identity::{PasswordHash, PasswordHasher, PlaintextPassword};

/// Argon2id password hasher/verifier.
pub struct Argon2PasswordHasher {
    argon2: Argon2<'static>,
}

impl Argon2PasswordHasher {
    /// Build the hasher with the default Argon2id parameters.
    pub fn new() -> Self {
        Self {
            argon2: Argon2::default(),
        }
    }
}

impl Default for Argon2PasswordHasher {
    fn default() -> Self {
        Self::new()
    }
}

impl PasswordHasher for Argon2PasswordHasher {
    fn hash(&self, password: &PlaintextPassword) -> PasswordHash {
        let salt = SaltString::generate(&mut OsRng);
        // SAFETY: Argon2 hashing with default params, a fresh valid salt, and a
        // password bounded to <=128 chars by PlaintextPassword cannot fail; the
        // port is infallible by contract.
        let phc = self
            .argon2
            .hash_password(password.expose().as_bytes(), &salt)
            .expect("argon2 default params + fresh salt never fail for a valid password")
            .to_string();
        PasswordHash::new(phc)
    }

    fn verify(&self, candidate: &str, hash: &PasswordHash) -> bool {
        // A corrupt/non-PHC stored hash must verify false, never panic, so one
        // bad row cannot break the login path.
        let Ok(parsed) = Phc::new(hash.as_str()) else {
            return false;
        };
        // Constant-time verification lives inside argon2's verify_password; we
        // never compare digests with `==`.
        self.argon2
            .verify_password(candidate.as_bytes(), &parsed)
            .is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kudicall_domain::identity::{PasswordHash, PlaintextPassword};

    fn hasher() -> Argon2PasswordHasher {
        Argon2PasswordHasher::new()
    }

    #[test]
    fn hash_produces_an_argon2id_phc_that_verifies() {
        let pw = PlaintextPassword::parse("correcthorse1").unwrap();
        let stored = hasher().hash(&pw);
        assert!(
            stored.as_str().starts_with("$argon2id$"),
            "expected an argon2id PHC string, got {}",
            stored.as_str()
        );
        assert!(hasher().verify("correcthorse1", &stored));
    }

    #[test]
    fn a_wrong_candidate_does_not_verify() {
        let stored = hasher().hash(&PlaintextPassword::parse("correcthorse1").unwrap());
        assert!(!hasher().verify("wrongpassword1", &stored));
    }

    #[test]
    fn a_malformed_stored_hash_verifies_false_without_panicking() {
        let bad = PasswordHash::new("not-a-valid-phc-string".to_string());
        assert!(!hasher().verify("anything12345", &bad));
    }

    #[test]
    fn two_hashes_of_the_same_password_differ_but_both_verify() {
        let pw = PlaintextPassword::parse("correcthorse1").unwrap();
        let a = hasher().hash(&pw);
        let b = hasher().hash(&pw);
        // A per-hash random salt makes the two PHC strings differ...
        assert_ne!(a.as_str(), b.as_str());
        // ...yet the same plaintext verifies against each.
        assert!(hasher().verify("correcthorse1", &a));
        assert!(hasher().verify("correcthorse1", &b));
    }
}

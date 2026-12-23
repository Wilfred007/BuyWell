//! Argon2 adapter for audit-only KYC identifier hashes.

use argon2::password_hash::rand_core::OsRng;
use argon2::password_hash::{PasswordHasher as _, SaltString};
use argon2::Argon2;
use async_trait::async_trait;
use kudicall_domain::error::DomainError;
use kudicall_domain::kyc::KycIdentifierHasher;

/// Produces independently salted Argon2id hashes of KYC identifiers.
pub struct Argon2KycIdentifierHasher;

impl Argon2KycIdentifierHasher {
    /// Build the hasher using RustCrypto's default Argon2id parameters.
    pub fn new() -> Self {
        Self
    }
}

impl Default for Argon2KycIdentifierHasher {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl KycIdentifierHasher for Argon2KycIdentifierHasher {
    async fn hash(&self, identifier: &str) -> Result<String, DomainError> {
        let salt = SaltString::generate(&mut OsRng);
        Argon2::default()
            .hash_password(identifier.as_bytes(), &salt)
            .map(|hash| hash.to_string())
            .map_err(|_| DomainError::Storage("KYC identifier hashing failed".to_string()))
    }
}

#[cfg(test)]
mod tests {
    use argon2::password_hash::{PasswordHash, PasswordVerifier as _};

    use super::*;

    #[tokio::test]
    async fn repeated_hashes_are_salted_and_verify() {
        let identifier = format!("{:011}", 123_456_789_u64);
        let first = Argon2KycIdentifierHasher::new()
            .hash(&identifier)
            .await
            .expect("hash succeeds");
        let second = Argon2KycIdentifierHasher::new()
            .hash(&identifier)
            .await
            .expect("hash succeeds");
        assert_ne!(first, second);

        let parsed = PasswordHash::new(&first).expect("valid generated PHC hash");
        assert!(Argon2::default()
            .verify_password(identifier.as_bytes(), &parsed)
            .is_ok());
    }
}

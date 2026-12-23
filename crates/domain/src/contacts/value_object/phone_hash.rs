//! The [`PhoneHash`] value object: a SHA-256 hex digest of a phone number,
//! used for privacy-preserving contact matching. Exactly one function
//! computes a hash from a real number — [`PhoneHash::from_phone_number`] —
//! so the matching algorithm cannot drift between the call site that hashes
//! a user's own verified phone (identity's `VerifyOtp`, via
//! `PhoneHashRegistrar`) and the call site that hashes uploaded contacts
//! (`SyncContacts`/`CheckContact`).

use sha2::{Digest, Sha256};

use crate::error::DomainError;
use crate::identity::PhoneNumber;

/// A 64-character lowercase hex SHA-256 digest of an E.164 phone number.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PhoneHash(String);

impl PhoneHash {
    /// Derive the hash of a validated phone number. Infallible — `PhoneNumber`
    /// is already validated, so hashing it cannot fail.
    pub fn from_phone_number(phone: &PhoneNumber) -> Self {
        let mut hasher = Sha256::new();
        hasher.update(phone.as_str().as_bytes());
        Self(format!("{:x}", hasher.finalize()))
    }

    /// Parse a stored hash value read back from a repository. Validates shape
    /// only (64 lowercase hex characters) — cannot verify it actually came
    /// from a real phone number.
    ///
    /// # Errors
    /// [`DomainError::InvalidPhoneHash`] if not exactly 64 lowercase hex
    /// characters.
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let valid = raw.len() == 64
            && raw
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if valid {
            Ok(Self(raw.to_string()))
        } else {
            Err(DomainError::InvalidPhoneHash)
        }
    }

    /// The hex digest string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_phone_number_produces_64_lowercase_hex_chars() {
        let phone = PhoneNumber::parse("+2348012345678").unwrap();
        let hash = PhoneHash::from_phone_number(&phone);
        assert_eq!(hash.as_str().len(), 64);
        assert!(hash
            .as_str()
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()));
    }

    #[test]
    fn from_phone_number_is_deterministic() {
        let phone = PhoneNumber::parse("+2348012345678").unwrap();
        assert_eq!(
            PhoneHash::from_phone_number(&phone),
            PhoneHash::from_phone_number(&phone)
        );
    }

    #[test]
    fn different_numbers_hash_differently() {
        let a = PhoneNumber::parse("+2348012345678").unwrap();
        let b = PhoneNumber::parse("+2348012345679").unwrap();
        assert_ne!(
            PhoneHash::from_phone_number(&a),
            PhoneHash::from_phone_number(&b)
        );
    }

    #[test]
    fn parse_round_trips_a_hash_produced_by_from_phone_number() {
        let phone = PhoneNumber::parse("+2348012345678").unwrap();
        let hash = PhoneHash::from_phone_number(&phone);
        let parsed = PhoneHash::parse(hash.as_str()).unwrap();
        assert_eq!(parsed, hash);
    }

    #[test]
    fn parse_rejects_malformed_input() {
        for bad in [
            "",
            "too-short",
            &"a".repeat(63),
            &"a".repeat(65),
            &"G".repeat(64),
            &"A".repeat(64),
        ] {
            assert_eq!(
                PhoneHash::parse(bad),
                Err(DomainError::InvalidPhoneHash),
                "should reject {bad:?}"
            );
        }
    }
}

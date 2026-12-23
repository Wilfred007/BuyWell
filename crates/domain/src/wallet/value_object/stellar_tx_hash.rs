//! [`StellarTxHash`]: the id of a Stellar transaction.

use std::fmt;

use crate::error::DomainError;

/// A transaction hash: 64 lowercase hexadecimal characters.
///
/// Together with an operation index it is the identity of one payment on
/// Stellar — a single transaction may carry several. Lowercase only, to match
/// both Horizon's output and the `stellar_observed_payments.tx_hash` CHECK; an
/// uppercase spelling of the same hash would otherwise be a second key for the
/// same payment and defeat the uniqueness the double-credit guard rests on.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StellarTxHash(String);

impl StellarTxHash {
    /// Accept a 64-character lowercase hex string.
    ///
    /// # Errors
    ///
    /// [`DomainError::InvalidStellarTxHash`] for anything else.
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let valid = raw.len() == 64
            && raw
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));

        if valid {
            Ok(Self(raw.to_string()))
        } else {
            Err(DomainError::InvalidStellarTxHash)
        }
    }

    /// The hash text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for StellarTxHash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VALID: &str = "3389e9f0f1a65f19736cacf544c2e825313e8447f569233bb8db39aa607c8889";

    #[test]
    fn a_lowercase_64_character_hex_hash_is_accepted() {
        assert_eq!(StellarTxHash::parse(VALID).unwrap().as_str(), VALID);
    }

    #[test]
    fn uppercase_is_refused_so_one_payment_has_one_spelling() {
        assert!(StellarTxHash::parse(&VALID.to_uppercase()).is_err());
    }

    #[test]
    fn the_wrong_length_or_alphabet_is_refused() {
        assert!(StellarTxHash::parse(&VALID[..63]).is_err());
        assert!(StellarTxHash::parse(&format!("{VALID}0")).is_err());
        assert!(StellarTxHash::parse(&format!("{}g", &VALID[..63])).is_err());
    }
}

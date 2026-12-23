//! The [`TransactionPin`] value object: a user's numeric transaction PIN.
//!
//! Two constructors because two different questions are asked of a PIN. A PIN
//! being *chosen* must be exactly six digits ([`TransactionPin::parse_new`]).
//! A PIN being *checked* is accepted at four to six digits
//! ([`TransactionPin::parse_candidate`]): the legacy system allowed 4-6, and
//! those users' stored hashes must keep verifying. `Debug` is redacted so a PIN
//! cannot reach a log. Hashing is the `PinHasher` port's job, not this type's.

use crate::error::DomainError;
use std::fmt;

/// The length every newly chosen PIN must have.
const NEW_PIN_LEN: usize = 6;
/// The shortest PIN legacy accepted (still verifiable).
const MIN_LEGACY_LEN: usize = 4;

/// A validated numeric PIN. Construct only through [`TransactionPin::parse_new`]
/// or [`TransactionPin::parse_candidate`].
#[derive(Clone, PartialEq, Eq)]
pub struct TransactionPin(String);

impl TransactionPin {
    /// Validate a PIN the user is choosing: exactly six ASCII digits.
    ///
    /// # Errors
    /// [`DomainError::InvalidPin`] otherwise.
    pub fn parse_new(raw: &str) -> Result<Self, DomainError> {
        if raw.len() == NEW_PIN_LEN && raw.bytes().all(|b| b.is_ascii_digit()) {
            Ok(Self(raw.to_owned()))
        } else {
            Err(DomainError::InvalidPin)
        }
    }

    /// Validate a PIN being checked against a stored hash: four to six ASCII
    /// digits, so PINs set under the legacy 4-6 rule still verify.
    ///
    /// # Errors
    /// [`DomainError::InvalidPin`] otherwise.
    pub fn parse_candidate(raw: &str) -> Result<Self, DomainError> {
        if (MIN_LEGACY_LEN..=NEW_PIN_LEN).contains(&raw.len())
            && raw.bytes().all(|b| b.is_ascii_digit())
        {
            Ok(Self(raw.to_owned()))
        } else {
            Err(DomainError::InvalidPin)
        }
    }

    /// The digits, for the infra hasher only. Never log or persist this.
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for TransactionPin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("TransactionPin([REDACTED])")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_pin_is_exactly_six_digits() {
        assert!(TransactionPin::parse_new("123456").is_ok());
        for bad in ["", "12345", "1234567", "12345a", "12 456", "١٢٣٤٥٦"] {
            assert_eq!(
                TransactionPin::parse_new(bad),
                Err(DomainError::InvalidPin),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn a_candidate_pin_accepts_the_legacy_four_to_six_digits() {
        for ok in ["1234", "12345", "123456"] {
            assert!(TransactionPin::parse_candidate(ok).is_ok(), "{ok:?}");
        }
        for bad in ["", "123", "1234567", "12a4", "+1234"] {
            assert_eq!(
                TransactionPin::parse_candidate(bad),
                Err(DomainError::InvalidPin),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn debug_does_not_leak_the_digits() {
        let pin = TransactionPin::parse_new("987654").unwrap();
        assert!(!format!("{pin:?}").contains("987654"));
    }
}

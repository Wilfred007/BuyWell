//! The [`PhoneNumber`] value object: an E.164 number validated at construction.

use crate::error::DomainError;

/// A phone number in E.164 form (`+` followed by 8–15 digits, first digit
/// non-zero). Invalid input cannot form this type — construct it only through
/// [`PhoneNumber::parse`]. Stored normalised (trimmed).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PhoneNumber(String);

impl PhoneNumber {
    /// Parse and validate a raw string as an E.164 phone number.
    ///
    /// # Errors
    /// [`DomainError::InvalidPhoneNumber`] if it is not `+` followed by 8–15
    /// digits with a non-zero first digit.
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let trimmed = raw.trim();
        let digits = trimmed
            .strip_prefix('+')
            .ok_or(DomainError::InvalidPhoneNumber)?;
        let len = digits.len();
        let all_ascii_digits = digits.bytes().all(|b| b.is_ascii_digit());
        let non_zero_lead = digits.as_bytes().first().is_some_and(|b| *b != b'0');
        if (8..=15).contains(&len) && all_ascii_digits && non_zero_lead {
            Ok(Self(trimmed.to_owned()))
        } else {
            Err(DomainError::InvalidPhoneNumber)
        }
    }

    /// The normalised E.164 string, e.g. `"+2348012345678"`.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Consume the value and return the owned normalised string.
    pub fn into_string(self) -> String {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn accepts_valid_e164_and_round_trips() {
        let p = PhoneNumber::parse("+2348012345678").unwrap();
        assert_eq!(p.as_str(), "+2348012345678");
    }

    #[test]
    fn trims_surrounding_whitespace() {
        let p = PhoneNumber::parse("  +2348012345678 ").unwrap();
        assert_eq!(p.as_str(), "+2348012345678");
    }

    #[test]
    fn rejects_missing_plus() {
        assert_eq!(
            PhoneNumber::parse("2348012345678"),
            Err(DomainError::InvalidPhoneNumber)
        );
    }

    #[test]
    fn rejects_non_digits_and_empty_and_leading_zero() {
        for bad in ["+234801234567a", "+", "", "+0348012345678", "+123"] {
            assert_eq!(
                PhoneNumber::parse(bad),
                Err(DomainError::InvalidPhoneNumber),
                "should reject {bad:?}"
            );
        }
    }

    #[test]
    fn rejects_too_long() {
        // 16 digits after '+' exceeds the E.164 maximum of 15.
        assert_eq!(
            PhoneNumber::parse("+1234567890123456"),
            Err(DomainError::InvalidPhoneNumber)
        );
    }

    proptest! {
        #[test]
        fn any_plus_then_8_to_15_nonzero_lead_digits_parses(
            first in 1u8..=9,
            rest in prop::collection::vec(0u8..=9, 7..=14),
        ) {
            let mut s = String::from("+");
            s.push((b'0' + first) as char);
            for d in rest { s.push((b'0' + d) as char); }
            let parsed = PhoneNumber::parse(&s).unwrap();
            prop_assert_eq!(parsed.as_str(), s.as_str());
        }
    }
}

//! The [`CircleName`] value object: a non-empty, length-bounded contact-group
//! display name.

use crate::error::DomainError;

/// A contact circle's display name. 1..=255 characters after trimming.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CircleName(String);

impl CircleName {
    /// Parse and validate a raw string as a circle name.
    ///
    /// # Errors
    /// [`DomainError::InvalidCircleName`] if empty (after trimming) or over
    /// 255 characters.
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.chars().count() > 255 {
            return Err(DomainError::InvalidCircleName);
        }
        Ok(Self(trimmed.to_string()))
    }

    /// The trimmed name string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_and_trims_a_valid_name() {
        assert_eq!(CircleName::parse("  Family  ").unwrap().as_str(), "Family");
    }

    #[test]
    fn rejects_empty_and_whitespace_only() {
        for bad in ["", "   "] {
            assert_eq!(CircleName::parse(bad), Err(DomainError::InvalidCircleName));
        }
    }

    #[test]
    fn rejects_over_length() {
        let long = "a".repeat(256);
        assert_eq!(
            CircleName::parse(&long),
            Err(DomainError::InvalidCircleName)
        );
    }

    #[test]
    fn accepts_exactly_255_chars() {
        let ok = "a".repeat(255);
        assert!(CircleName::parse(&ok).is_ok());
    }
}

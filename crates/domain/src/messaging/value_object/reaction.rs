//! A bounded chat reaction value.

use crate::error::DomainError;

/// A trimmed reaction containing at most eight Unicode scalar values and 32 bytes.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Reaction(String);

impl Reaction {
    /// Parses untrusted reaction text.
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let value = raw.trim();
        if value.is_empty() || value.chars().count() > 8 || value.len() > 32 {
            return Err(DomainError::InvalidReaction);
        }
        Ok(Self(value.to_string()))
    }

    /// Stable stored and wire form.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Rehydrates a database value already protected by constraints.
    pub fn from_stored(value: String) -> Self {
        Self(value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_and_accepts_bounded_reactions() {
        assert_eq!(Reaction::parse("  👍🏽  ").unwrap().as_str(), "👍🏽");
        assert!(Reaction::parse("12345678").is_ok());
    }

    #[test]
    fn rejects_empty_and_overflow() {
        assert_eq!(Reaction::parse("   "), Err(DomainError::InvalidReaction));
        assert_eq!(
            Reaction::parse("123456789"),
            Err(DomainError::InvalidReaction)
        );
        assert_eq!(
            Reaction::parse("😀😀😀😀😀😀😀😀😀"),
            Err(DomainError::InvalidReaction)
        );
    }
}

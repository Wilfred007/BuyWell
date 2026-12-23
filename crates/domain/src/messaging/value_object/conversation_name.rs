//! The [`ConversationName`] value object: a non-empty, length-bounded group
//! conversation display name.

use crate::error::DomainError;

/// A group conversation's display name. 1..=255 characters after trimming.
/// `None` for a direct conversation — see `Conversation::create_direct`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConversationName(String);

impl ConversationName {
    /// Parse and validate a raw string as a conversation name.
    ///
    /// # Errors
    /// [`DomainError::InvalidConversationName`] if empty (after trimming) or
    /// over 255 characters.
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.chars().count() > 255 {
            return Err(DomainError::InvalidConversationName);
        }
        Ok(Self(trimmed.to_string()))
    }

    /// The trimmed name string.
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Wraps an already-validated string read back from storage. Does not
    /// re-validate — a trusted-source constructor for `infra`'s row mapping
    /// only, never called from a use case with untrusted input.
    pub fn from_stored(raw: String) -> Self {
        Self(raw)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_and_trims_a_valid_name() {
        assert_eq!(
            ConversationName::parse("  Weekend trip  ")
                .unwrap()
                .as_str(),
            "Weekend trip"
        );
    }

    #[test]
    fn rejects_empty_and_whitespace_only() {
        for bad in ["", "   "] {
            assert_eq!(
                ConversationName::parse(bad),
                Err(DomainError::InvalidConversationName)
            );
        }
    }

    #[test]
    fn rejects_over_length() {
        let long = "a".repeat(256);
        assert_eq!(
            ConversationName::parse(&long),
            Err(DomainError::InvalidConversationName)
        );
    }

    #[test]
    fn accepts_exactly_255_chars() {
        let ok = "a".repeat(255);
        assert!(ConversationName::parse(&ok).is_ok());
    }

    #[test]
    fn from_stored_does_not_revalidate() {
        // A stored value that would fail `parse` today must still round-trip.
        let name = ConversationName::from_stored(String::new());
        assert_eq!(name.as_str(), "");
    }
}

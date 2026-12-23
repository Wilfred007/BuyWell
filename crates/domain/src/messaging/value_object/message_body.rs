//! The [`MessageBody`] value object: a non-empty, length-bounded message
//! text.

use crate::error::DomainError;

/// A message's text content. Rejects an empty or all-whitespace body, or one
/// over [`MessageBody::MAX_CHARS`] characters — but unlike
/// [`ConversationName`](super::ConversationName), the raw (untrimmed) input
/// is stored as-is: a message's leading/trailing whitespace is user content,
/// not noise to normalize away.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MessageBody(String);

impl MessageBody {
    /// The maximum number of characters a message body may contain.
    pub const MAX_CHARS: usize = 4096;

    /// Parse and validate a raw string as a message body.
    ///
    /// # Errors
    /// [`DomainError::InvalidMessageBody`] if empty or all-whitespace, or if
    /// over [`Self::MAX_CHARS`] characters (measured on the raw, untrimmed
    /// input).
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        if raw.trim().is_empty() || raw.chars().count() > Self::MAX_CHARS {
            return Err(DomainError::InvalidMessageBody);
        }
        Ok(Self(raw.to_string()))
    }

    /// The raw (untrimmed) message text.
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
    fn accepts_a_normal_message() {
        assert_eq!(MessageBody::parse("hello").unwrap().as_str(), "hello");
    }

    #[test]
    fn preserves_surrounding_whitespace() {
        assert_eq!(MessageBody::parse("  hi  ").unwrap().as_str(), "  hi  ");
    }

    #[test]
    fn rejects_empty_and_whitespace_only() {
        for bad in ["", "   ", "\n\t"] {
            assert_eq!(
                MessageBody::parse(bad),
                Err(DomainError::InvalidMessageBody)
            );
        }
    }

    #[test]
    fn rejects_over_length() {
        let long = "a".repeat(MessageBody::MAX_CHARS + 1);
        assert_eq!(
            MessageBody::parse(&long),
            Err(DomainError::InvalidMessageBody)
        );
    }

    #[test]
    fn accepts_exactly_max_chars() {
        let ok = "a".repeat(MessageBody::MAX_CHARS);
        assert!(MessageBody::parse(&ok).is_ok());
    }

    #[test]
    fn from_stored_does_not_revalidate() {
        let body = MessageBody::from_stored(String::new());
        assert_eq!(body.as_str(), "");
    }
}

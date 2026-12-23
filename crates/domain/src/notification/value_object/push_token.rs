//! The [`PushToken`] value object: a non-empty, length-bounded push
//! registration token.

use crate::error::DomainError;

/// An opaque push-provider registration token (an FCM/APNs token as issued to
/// the client device). 1..=4096 characters after trimming — registration
/// tokens can run long, unlike most user-supplied strings in this codebase.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PushToken(String);

impl PushToken {
    /// Parse and validate a raw string as a push token.
    ///
    /// # Errors
    /// [`DomainError::InvalidPushToken`] if empty (after trimming) or over
    /// 4096 characters.
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.chars().count() > 4096 {
            return Err(DomainError::InvalidPushToken);
        }
        Ok(Self(trimmed.to_string()))
    }

    /// The trimmed token string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_and_trims_a_valid_token() {
        assert_eq!(
            PushToken::parse("  a-real-looking-fcm-token  ")
                .unwrap()
                .as_str(),
            "a-real-looking-fcm-token"
        );
    }

    #[test]
    fn rejects_empty_and_whitespace_only() {
        for bad in ["", "   "] {
            assert_eq!(PushToken::parse(bad), Err(DomainError::InvalidPushToken));
        }
    }

    #[test]
    fn rejects_over_length() {
        let long = "a".repeat(4097);
        assert_eq!(PushToken::parse(&long), Err(DomainError::InvalidPushToken));
    }

    #[test]
    fn accepts_exactly_4096_chars() {
        let ok = "a".repeat(4096);
        assert!(PushToken::parse(&ok).is_ok());
    }
}

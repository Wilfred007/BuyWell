//! The [`DeviceIdentifier`] value object: a non-empty, length-bounded
//! client-generated device id.

use crate::error::DomainError;

/// An opaque, client-generated identifier for one physical device. This is
/// the upsert key for a device token: re-registering the same
/// `(user_id, device_identifier)` updates the existing row rather than
/// creating a duplicate. 1..=255 characters after trimming.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct DeviceIdentifier(String);

impl DeviceIdentifier {
    /// Parse and validate a raw string as a device identifier.
    ///
    /// # Errors
    /// [`DomainError::InvalidDeviceIdentifier`] if empty (after trimming) or
    /// over 255 characters.
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.chars().count() > 255 {
            return Err(DomainError::InvalidDeviceIdentifier);
        }
        Ok(Self(trimmed.to_string()))
    }

    /// The trimmed identifier string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_and_trims_a_valid_identifier() {
        assert_eq!(
            DeviceIdentifier::parse("  iphone-15-pro-abc123  ")
                .unwrap()
                .as_str(),
            "iphone-15-pro-abc123"
        );
    }

    #[test]
    fn rejects_empty_and_whitespace_only() {
        for bad in ["", "   "] {
            assert_eq!(
                DeviceIdentifier::parse(bad),
                Err(DomainError::InvalidDeviceIdentifier)
            );
        }
    }

    #[test]
    fn rejects_over_length() {
        let long = "a".repeat(256);
        assert_eq!(
            DeviceIdentifier::parse(&long),
            Err(DomainError::InvalidDeviceIdentifier)
        );
    }

    #[test]
    fn accepts_exactly_255_chars() {
        let ok = "a".repeat(255);
        assert!(DeviceIdentifier::parse(&ok).is_ok());
    }
}

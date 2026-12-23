//! The [`Email`] value object: a syntactically-valid email, normalised to
//! trimmed lowercase at construction.

use crate::error::DomainError;

/// An email address, validated and normalised (trimmed, lowercased) at
/// construction. Construct only through [`Email::parse`]. Not a full RFC 5322
/// parser — a pragmatic check: one `@`, non-empty local and domain parts, a dot
/// in the domain, no whitespace, and a sane length bound.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Email(String);

impl Email {
    /// Parse and validate a raw string as an email, normalising to trimmed
    /// lowercase.
    ///
    /// # Errors
    /// [`DomainError::InvalidEmail`] if it is empty, too long (> 254), contains
    /// whitespace, does not have exactly one `@` with non-empty sides, or the
    /// domain has no `.`.
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.len() > 254 || trimmed.chars().any(|c| c.is_whitespace()) {
            return Err(DomainError::InvalidEmail);
        }
        let mut parts = trimmed.split('@');
        let (local, domain) = match (parts.next(), parts.next(), parts.next()) {
            (Some(local), Some(domain), None) => (local, domain),
            _ => return Err(DomainError::InvalidEmail),
        };
        if local.is_empty() || domain.is_empty() || !domain.contains('.') {
            return Err(DomainError::InvalidEmail);
        }
        Ok(Self(trimmed.to_ascii_lowercase()))
    }

    /// The normalised email string, e.g. `"admin@kudicall.com"`.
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

    #[test]
    fn accepts_and_normalises_a_valid_email() {
        let e = Email::parse("  Admin@KudiCall.COM ").unwrap();
        assert_eq!(e.as_str(), "admin@kudicall.com");
    }

    #[test]
    fn rejects_invalid_forms() {
        for bad in [
            "",
            "  ",
            "no-at-sign",
            "a@b",
            "@domain.com",
            "local@",
            "two@@at.com",
            "has space@x.com",
            "a@b c.com",
        ] {
            assert_eq!(
                Email::parse(bad),
                Err(DomainError::InvalidEmail),
                "should reject {bad:?}"
            );
        }
    }

    #[test]
    fn rejects_over_length() {
        let long = format!("{}@example.com", "a".repeat(250));
        assert_eq!(Email::parse(&long), Err(DomainError::InvalidEmail));
    }
}

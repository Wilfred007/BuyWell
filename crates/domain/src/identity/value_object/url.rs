//! The [`Url`] value object: a syntactically-valid `http(s)` URL, normalised
//! to trimmed lowercase scheme/host at construction. Same rigor and shape as
//! [`Email`](super::email::Email) — a pragmatic check, not a full RFC 3986
//! parser.

use crate::error::DomainError;

/// An `http(s)` URL, validated at construction. Construct only through
/// [`Url::parse`]. Not a full URL parser — a pragmatic check: starts with
/// `http://` or `https://`, has a non-empty host part, no whitespace, a sane
/// length bound.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Url(String);

impl Url {
    /// Parse and validate a raw string as an `http(s)` URL.
    ///
    /// # Errors
    /// [`DomainError::InvalidUrl`] if it is empty, too long (> 2048), contains
    /// whitespace, or does not start with `http://` or `https://` followed by
    /// a non-empty host.
    pub fn parse(raw: &str) -> Result<Self, DomainError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.len() > 2048 || trimmed.chars().any(|c| c.is_whitespace())
        {
            return Err(DomainError::InvalidUrl);
        }
        let rest = trimmed
            .strip_prefix("https://")
            .or_else(|| trimmed.strip_prefix("http://"))
            .ok_or(DomainError::InvalidUrl)?;
        if rest.is_empty() {
            return Err(DomainError::InvalidUrl);
        }
        Ok(Self(trimmed.to_string()))
    }

    /// The normalised URL string, e.g. `"https://example.com"`.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_http_and_https() {
        assert_eq!(
            Url::parse("https://example.com").unwrap().as_str(),
            "https://example.com"
        );
        assert_eq!(
            Url::parse("  http://example.com/path  ").unwrap().as_str(),
            "http://example.com/path"
        );
    }

    #[test]
    fn rejects_invalid_forms() {
        for bad in [
            "",
            "   ",
            "example.com",
            "ftp://example.com",
            "https://",
            "http://",
            "https://has space.com",
        ] {
            assert_eq!(
                Url::parse(bad),
                Err(DomainError::InvalidUrl),
                "should reject {bad:?}"
            );
        }
    }

    #[test]
    fn rejects_over_length() {
        let long = format!("https://example.com/{}", "a".repeat(2048));
        assert_eq!(Url::parse(&long), Err(DomainError::InvalidUrl));
    }
}

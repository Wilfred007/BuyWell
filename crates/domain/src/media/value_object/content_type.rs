//! The [`ContentType`] value object: a MIME type validated against the
//! allowlist for a given [`MediaKind`].

use crate::error::DomainError;
use crate::media::value_object::MediaKind;

/// A validated MIME type, scoped to the [`MediaKind`] it was validated
/// against. `Image` is checked against a fixed allowlist (Cloudflare Images
/// only serves recognised image formats); `File` accepts any content type —
/// R2 has no processing pipeline for an unrecognised type to exploit, unlike
/// Cloudflare Images. Revisit if a concrete abuse case shows up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContentType(String);

impl ContentType {
    /// The content types Cloudflare Images accepts, matching legacy's real
    /// default allowlist (`cloudflare_service.rs`).
    const IMAGE_ALLOWLIST: &'static [&'static str] = &[
        "image/jpeg",
        "image/png",
        "image/gif",
        "image/webp",
        "image/svg+xml",
    ];

    /// Validate `raw` against the allowlist for `kind`.
    ///
    /// # Errors
    /// [`DomainError::UnsupportedContentType`] if `kind` is `Image` and `raw`
    /// is not in [`Self::IMAGE_ALLOWLIST`].
    pub fn parse(kind: MediaKind, raw: &str) -> Result<Self, DomainError> {
        match kind {
            MediaKind::Image if !Self::IMAGE_ALLOWLIST.contains(&raw) => {
                Err(DomainError::UnsupportedContentType)
            }
            _ => Ok(Self(raw.to_string())),
        }
    }

    /// The validated MIME type string.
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
    fn accepts_every_allowlisted_image_type() {
        for ct in ContentType::IMAGE_ALLOWLIST {
            assert!(ContentType::parse(MediaKind::Image, ct).is_ok());
        }
    }

    #[test]
    fn rejects_a_non_allowlisted_image_type() {
        assert_eq!(
            ContentType::parse(MediaKind::Image, "text/plain"),
            Err(DomainError::UnsupportedContentType)
        );
    }

    #[test]
    fn accepts_any_content_type_for_a_file() {
        assert!(ContentType::parse(MediaKind::File, "application/pdf").is_ok());
        assert!(ContentType::parse(MediaKind::File, "video/mp4").is_ok());
    }

    #[test]
    fn from_stored_does_not_revalidate() {
        let ct = ContentType::from_stored("text/plain".to_string());
        assert_eq!(ct.as_str(), "text/plain");
    }
}

//! The [`MediaKind`] value object.

/// Which provider a media object is stored with. This *is* the dispatch key
/// for [`crate::media::MediaStorage`] — `Image` always routes to Cloudflare
/// Images, `File` always routes to R2. There is no separate provider field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKind {
    /// A photo, stored with Cloudflare Images (direct-upload, variants,
    /// delivery CDN).
    Image,
    /// Any other file, stored as a raw object in R2.
    File,
}

impl MediaKind {
    /// The stable text form persisted in the `kind` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            MediaKind::Image => "image",
            MediaKind::File => "file",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "image" => Some(MediaKind::Image),
            "file" => Some(MediaKind::File),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_text() {
        for k in [MediaKind::Image, MediaKind::File] {
            assert_eq!(MediaKind::parse(k.as_str()), Some(k));
        }
        assert_eq!(MediaKind::parse("???"), None);
    }
}

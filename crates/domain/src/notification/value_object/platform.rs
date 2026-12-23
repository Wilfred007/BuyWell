//! The [`Platform`] enum: which push transport a device token belongs to.

/// A device's platform. Purely descriptive — routing on this happens in the
/// push adapter, not here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    /// Apple iOS.
    Ios,
    /// Android.
    Android,
    /// Web push.
    Web,
}

impl Platform {
    /// The stable text form persisted in the `platform` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            Platform::Ios => "ios",
            Platform::Android => "android",
            Platform::Web => "web",
        }
    }

    /// Parse the persisted (or client-supplied) text form. Unknown text →
    /// `None` — validation of client input happens at the api layer, which
    /// turns `None` into a field-level 422 (mirrors `CircleType::parse`).
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "ios" => Some(Platform::Ios),
            "android" => Some(Platform::Android),
            "web" => Some(Platform::Web),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_every_valid_string() {
        assert_eq!(Platform::parse("ios"), Some(Platform::Ios));
        assert_eq!(Platform::parse("android"), Some(Platform::Android));
        assert_eq!(Platform::parse("web"), Some(Platform::Web));
    }

    #[test]
    fn rejects_unknown_strings() {
        assert_eq!(Platform::parse("blackberry"), None);
        assert_eq!(Platform::parse(""), None);
        assert_eq!(Platform::parse("IOS"), None);
    }

    #[test]
    fn round_trips_through_as_str() {
        for platform in [Platform::Ios, Platform::Android, Platform::Web] {
            assert_eq!(Platform::parse(platform.as_str()), Some(platform));
        }
    }
}

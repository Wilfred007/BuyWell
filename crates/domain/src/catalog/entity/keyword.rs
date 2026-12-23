//! The [`Keyword`] entity.

use chrono::{DateTime, Utc};
use kudicall_common::KeywordId;

/// A catalog keyword. Deliberately flat — no store-category link (the
/// store-category taxonomy doesn't exist in this workspace yet; see spec
/// `2026-08-05-catalog-keywords.md` §2) — and no validated name value object,
/// since this slice has no create/update path for anything untrusted to flow
/// through (curation is a future admin slice).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Keyword {
    /// This keyword's id.
    pub id: KeywordId,
    /// Display name.
    pub name: String,
    /// Optional free-text description.
    pub description: Option<String>,
    /// Optional icon (a UUID media reference or an emoji, matching legacy's
    /// pragmatic "supports UUIDs or emojis" field).
    pub icon: Option<String>,
    /// A full URL for the keyword's picture, carried over from the old
    /// platform. `icon` alone is an image id a client cannot display.
    pub image_url: Option<String>,
    /// Whether this keyword is currently offered — inactive keywords are
    /// excluded from `KeywordRepository::list_active`.
    pub is_active: bool,
    /// When this row was created.
    pub created_at: DateTime<Utc>,
}

impl Keyword {
    /// Build a `Keyword` from already-known fields. Infallible — there is no
    /// invariant to violate on a flat record with no validated sub-fields.
    pub fn new(
        id: KeywordId,
        name: String,
        description: Option<String>,
        icon: Option<String>,
        is_active: bool,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            name,
            description,
            icon,
            image_url: None,
            is_active,
            created_at: now,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn new_sets_every_field() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let id = KeywordId::generate();
        let k = Keyword::new(
            id,
            "Jollof Rice".to_string(),
            Some("Nigerian rice dishes".to_string()),
            Some("🍚".to_string()),
            true,
            now,
        );
        assert_eq!(k.id, id);
        assert_eq!(k.name, "Jollof Rice");
        assert_eq!(k.description, Some("Nigerian rice dishes".to_string()));
        assert_eq!(k.icon, Some("🍚".to_string()));
        assert!(k.is_active);
        assert_eq!(k.created_at, now);
    }
}

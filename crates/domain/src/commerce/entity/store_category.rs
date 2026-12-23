//! The [`StoreCategory`] entity: a shared, admin-curated store business-type
//! taxonomy (e.g. "Restaurant", "Pharmacy").
//!
//! Deliberately separate from [`CatalogCategory`](super::CatalogCategory)
//! (D13's product/service taxonomy) — this classifies the store itself, not
//! what it sells.

use chrono::{DateTime, Utc};
use kudicall_common::{MediaId, StoreCategoryId};

/// A store business-type category. Admin-managed; stores are tagged into it
/// via assignment, not by owning a row here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreCategory {
    /// This category's identifier.
    pub id: StoreCategoryId,
    /// Display name, globally unique.
    pub name: String,
    /// Optional explanatory text.
    pub description: Option<String>,
    /// Optional icon, a ready media object.
    pub icon_media_id: Option<MediaId>,
    /// The icon's public URL, ready to display: the media object's URL when
    /// `icon_media_id` is set, otherwise the icon carried over from the old
    /// platform. Filled in when a category is read; writes ignore it.
    pub icon_url: Option<String>,
    /// How many active stores are tagged with this category. Filled in when a
    /// category is read; writes ignore it.
    pub total_stores: u64,
    /// Whether the category may currently be assigned/browsed.
    pub is_active: bool,
    /// When the category was created.
    pub created_at: DateTime<Utc>,
    /// When the category was last updated.
    pub updated_at: DateTime<Utc>,
}

impl StoreCategory {
    /// Build a new active category. `now` comes from the caller's injected
    /// `Clock`.
    pub fn new(
        id: StoreCategoryId,
        name: String,
        description: Option<String>,
        icon_media_id: Option<MediaId>,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            name,
            description,
            icon_media_id,
            icon_url: None,
            total_stores: 0,
            is_active: true,
            created_at: now,
            updated_at: now,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn new_category_is_active_by_default() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let category = StoreCategory::new(
            StoreCategoryId::generate(),
            "Restaurant".to_string(),
            None,
            None,
            now,
        );
        assert!(category.is_active);
        assert_eq!(category.created_at, now);
        assert_eq!(category.updated_at, now);
    }
}

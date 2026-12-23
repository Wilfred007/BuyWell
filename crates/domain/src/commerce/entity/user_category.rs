//! The [`UserCategory`] entity: one user's own private category (D15).
//!
//! Deliberately separate from [`CatalogCategory`](super::CatalogCategory)
//! (D13's shared, platform-managed taxonomy) and from
//! [`ProductGroup`](super::ProductGroup) (D14's store-scoped product
//! grouping): a user category belongs to a person, not a store, is never a
//! store's public taxonomy tag, and is not visible to anyone but its owner.

use chrono::{DateTime, Utc};
use kudicall_common::{MediaId, UserCategoryId, UserId};

/// A user-owned private category. Unique per user by name (DB-enforced), not
/// globally.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserCategory {
    /// This category's identifier.
    pub id: UserCategoryId,
    /// The user who owns this category. No one else can read, rename, or
    /// delete it.
    pub user_id: UserId,
    /// The category's display name. Unique within the owning user, not
    /// globally.
    pub name: String,
    /// Optional longer description.
    pub description: Option<String>,
    /// Optional icon, a ready media object owned by the same media context
    /// `Service`/`ProductGroup` images use.
    pub icon_media_id: Option<MediaId>,
    /// When the category was created.
    pub created_at: DateTime<Utc>,
    /// When the category was last updated.
    pub updated_at: DateTime<Utc>,
}

impl UserCategory {
    /// Build a new category. `now` comes from the caller's injected `Clock`.
    pub fn new(
        id: UserCategoryId,
        user_id: UserId,
        name: String,
        description: Option<String>,
        icon_media_id: Option<MediaId>,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            user_id,
            name,
            description,
            icon_media_id,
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
    fn new_builds_the_given_fields() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let id = UserCategoryId::generate();
        let user_id = UserId::generate();
        let icon = MediaId::generate();
        let category = UserCategory::new(
            id,
            user_id,
            "Suppliers".to_string(),
            Some("People I buy from".to_string()),
            Some(icon),
            now,
        );
        assert_eq!(category.id, id);
        assert_eq!(category.user_id, user_id);
        assert_eq!(category.name, "Suppliers");
        assert_eq!(category.description.as_deref(), Some("People I buy from"));
        assert_eq!(category.icon_media_id, Some(icon));
        assert_eq!(category.created_at, now);
        assert_eq!(category.updated_at, now);
    }
}

//! The [`ProductGroup`] entity: one store's own grouping of its products
//! (e.g. "Combo meals", "New arrivals").
//!
//! Deliberately separate from [`CatalogCategory`](super::CatalogCategory):
//! that table is the shared, platform-managed taxonomy (D13/D18) with a
//! globally-unique name. A store's own grouping is private to that store and
//! must not collide with another store's group of the same name — folding
//! the two into one table would force either a name collision across stores
//! or a schema change to the shared taxonomy for a feature that isn't
//! platform-wide.

use chrono::{DateTime, Utc};
use kudicall_common::{ProductGroupId, StoreId};

/// A store-defined grouping of its own products.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProductGroup {
    /// This group's identifier.
    pub id: ProductGroupId,
    /// The store that owns this group.
    pub store_id: StoreId,
    /// The group's display name. Unique within the owning store, not
    /// globally.
    pub name: String,
    /// When the group was created.
    pub created_at: DateTime<Utc>,
    /// When the group was last renamed.
    pub updated_at: DateTime<Utc>,
}

impl ProductGroup {
    /// Build a new group. `now` comes from the caller's injected `Clock`.
    pub fn new(id: ProductGroupId, store_id: StoreId, name: String, now: DateTime<Utc>) -> Self {
        Self {
            id,
            store_id,
            name,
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
        let id = ProductGroupId::generate();
        let store_id = StoreId::generate();
        let group = ProductGroup::new(id, store_id, "Combo meals".to_string(), now);
        assert_eq!(group.id, id);
        assert_eq!(group.store_id, store_id);
        assert_eq!(group.name, "Combo meals");
        assert_eq!(group.created_at, now);
        assert_eq!(group.updated_at, now);
    }
}

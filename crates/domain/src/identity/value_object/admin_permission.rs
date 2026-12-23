//! The [`AdminPermission`] enum and [`AdminPermissionSet`] — the units of
//! **admin** authorization, deliberately separate from the user-facing
//! [`Permission`](crate::identity::Permission). Keeping the two enums disjoint
//! makes it a type error to check an admin capability against a set derived
//! from a [`UserRole`](crate::identity::UserRole), and vice versa.
//!
//! Permissions are **derived from an admin's role** (see
//! [`admin_permissions_for`](crate::identity::admin_permissions_for)); they are
//! never persisted. The set grows one variant per admin feature slice, and each
//! slice decides in its own spec which roles hold the variant it adds.

use std::collections::HashSet;

/// A single admin authorization capability. Checked by the `AdminAuthorized<P>`
/// extractor in the api layer; the marker types there map one-to-one onto these
/// variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AdminPermission {
    /// Read one's own admin account — id, email, role, permissions. Every admin
    /// role holds it; it is the admin twin of `Permission::ViewOwnProfile`.
    ViewAdminProfile,
    /// Create, retire, and re-role other administrators. Superadmin only. No
    /// route consumes it yet (admin management is a later slice); it exists so
    /// the deny path of the gate is real and tested.
    ManageAdmins,
    /// Create, rename, deactivate, and delete the shared store-taxonomy
    /// categories. Ops only.
    ManageStoreCategories,
    /// Read the promotion activity leaderboard. This is a read-only view —
    /// it grants nothing about actually paying a winner, which stays a
    /// manual, off-platform action by whoever holds this permission.
    ViewPromotionLeaderboard,
}

impl AdminPermission {
    /// A stable snake-case label, for diagnostics, logging, and the `/me`
    /// response. Not persisted.
    pub fn as_str(&self) -> &'static str {
        match self {
            AdminPermission::ViewAdminProfile => "view_admin_profile",
            AdminPermission::ManageAdmins => "manage_admins",
            AdminPermission::ManageStoreCategories => "manage_store_categories",
            AdminPermission::ViewPromotionLeaderboard => "view_promotion_leaderboard",
        }
    }
}

/// A set of admin permissions a principal holds. Computed from the role at
/// request time, never stored.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AdminPermissionSet(HashSet<AdminPermission>);

impl AdminPermissionSet {
    /// Whether the set grants `permission`.
    pub fn contains(&self, permission: AdminPermission) -> bool {
        self.0.contains(&permission)
    }

    /// Iterate the granted permissions. Order is unspecified; sort by
    /// `as_str()` if a caller needs a stable rendering.
    pub fn iter(&self) -> impl Iterator<Item = &AdminPermission> {
        self.0.iter()
    }

    /// How many permissions the set grants.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether the set grants nothing. A role that reaches this state can do
    /// nothing at all, which is a bug in `admin_permissions_for`.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl FromIterator<AdminPermission> for AdminPermissionSet {
    fn from_iter<I: IntoIterator<Item = AdminPermission>>(iter: I) -> Self {
        Self(iter.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_labels() {
        assert_eq!(
            AdminPermission::ViewAdminProfile.as_str(),
            "view_admin_profile"
        );
        assert_eq!(AdminPermission::ManageAdmins.as_str(), "manage_admins");
        assert_eq!(
            AdminPermission::ManageStoreCategories.as_str(),
            "manage_store_categories"
        );
        assert_eq!(
            AdminPermission::ViewPromotionLeaderboard.as_str(),
            "view_promotion_leaderboard"
        );
    }

    #[test]
    fn a_set_contains_only_its_members() {
        let set: AdminPermissionSet = [AdminPermission::ViewAdminProfile].into_iter().collect();
        assert!(set.contains(AdminPermission::ViewAdminProfile));
        assert!(!set.contains(AdminPermission::ManageAdmins));
        assert_eq!(set.len(), 1);
        assert!(!set.is_empty());
    }

    #[test]
    fn the_default_set_is_empty() {
        let set = AdminPermissionSet::default();
        assert!(set.is_empty());
        assert_eq!(set.len(), 0);
        assert!(set.iter().next().is_none());
    }
}

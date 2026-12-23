//! The [`Permission`] enum and [`PermissionSet`] — the units of authorization.
//! Permissions are **derived from a user's role** (see
//! [`permissions_for`](crate::identity::permissions_for)); they are never
//! persisted. The set grows one variant per feature slice.

use std::collections::HashSet;

/// A single authorization capability. Checked by the `Authorized<P>` extractor in
/// the api layer; the marker types there map one-to-one onto these variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Permission {
    /// Read one's own account/profile (every authenticated user).
    ViewOwnProfile,
    /// Manage a storefront and its catalog (sellers only).
    ManageStore,
    /// Sync/check phone contacts and manage discoverability (every
    /// authenticated user).
    UseContacts,
    /// Create and manage contact circles/groups (every authenticated user).
    ManageContactCircles,
    /// Register/list/unregister push device tokens and manage notification
    /// preferences (every authenticated user).
    ManageNotificationSettings,
    /// Create and manage one's own saved delivery addresses (every
    /// authenticated user).
    ManageAddresses,
    /// Create and manage one's own private categories (every authenticated
    /// user).
    ManageUserCategories,
    /// Start conversations and send messages (every authenticated user).
    UseMessaging,
    /// Read one's own wallet balance and move one's own money — transfers and
    /// funding (every authenticated user). Buying and selling are gated
    /// separately; holding a wallet is not a commercial capability.
    UseWallet,
    /// List keywords and manage one's own favourites (every authenticated
    /// user).
    UseCatalog,
    /// Create, confirm, read, and delete one's own media objects (every
    /// authenticated user).
    ManageOwnMedia,
    /// Place, receive, and manage calls (every authenticated user).
    UseCalls,
    /// Block and unblock other users and set one's own presence-sharing
    /// preference (every authenticated user).
    ManageOwnPrivacy,
}

impl Permission {
    /// A stable snake-case label, for diagnostics and logging. Not persisted.
    pub fn as_str(&self) -> &'static str {
        match self {
            Permission::ViewOwnProfile => "view_own_profile",
            Permission::ManageStore => "manage_store",
            Permission::UseContacts => "use_contacts",
            Permission::ManageContactCircles => "manage_contact_circles",
            Permission::ManageNotificationSettings => "manage_notification_settings",
            Permission::ManageAddresses => "manage_addresses",
            Permission::ManageUserCategories => "manage_user_categories",
            Permission::UseMessaging => "use_messaging",
            Permission::UseWallet => "use_wallet",
            Permission::UseCatalog => "use_catalog",
            Permission::ManageOwnMedia => "manage_own_media",
            Permission::UseCalls => "use_calls",
            Permission::ManageOwnPrivacy => "manage_own_privacy",
        }
    }
}

/// A set of permissions a principal holds. Computed from role at request time.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PermissionSet(HashSet<Permission>);

impl PermissionSet {
    /// Whether the set grants `permission`.
    pub fn contains(&self, permission: Permission) -> bool {
        self.0.contains(&permission)
    }

    /// Iterate the granted permissions.
    pub fn iter(&self) -> impl Iterator<Item = &Permission> {
        self.0.iter()
    }
}

impl FromIterator<Permission> for PermissionSet {
    fn from_iter<I: IntoIterator<Item = Permission>>(iter: I) -> Self {
        Self(iter.into_iter().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_has_a_stable_label() {
        assert_eq!(Permission::ViewOwnProfile.as_str(), "view_own_profile");
        assert_eq!(Permission::ManageStore.as_str(), "manage_store");
        assert_eq!(Permission::UseContacts.as_str(), "use_contacts");
        assert_eq!(
            Permission::ManageContactCircles.as_str(),
            "manage_contact_circles"
        );
        assert_eq!(Permission::ManageAddresses.as_str(), "manage_addresses");
        assert_eq!(
            Permission::ManageUserCategories.as_str(),
            "manage_user_categories"
        );
        assert_eq!(
            Permission::ManageNotificationSettings.as_str(),
            "manage_notification_settings"
        );
        assert_eq!(Permission::UseMessaging.as_str(), "use_messaging");
        assert_eq!(Permission::UseWallet.as_str(), "use_wallet");
        assert_eq!(Permission::UseCatalog.as_str(), "use_catalog");
        assert_eq!(Permission::ManageOwnMedia.as_str(), "manage_own_media");
        assert_eq!(Permission::ManageOwnPrivacy.as_str(), "manage_own_privacy");
        assert_eq!(Permission::UseCalls.as_str(), "use_calls");
    }

    #[test]
    fn set_contains_only_its_members() {
        let set: PermissionSet = [Permission::ViewOwnProfile].into_iter().collect();
        assert!(set.contains(Permission::ViewOwnProfile));
        assert!(!set.contains(Permission::ManageStore));
    }

    #[test]
    fn default_set_is_empty() {
        let set = PermissionSet::default();
        assert!(!set.contains(Permission::ViewOwnProfile));
        assert_eq!(set.iter().count(), 0);
    }
}

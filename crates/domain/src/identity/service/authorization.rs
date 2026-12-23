//! The authorization policy: [`permissions_for`] maps a [`UserRole`] to the set
//! of permissions it grants. This is the single source of role→permission truth;
//! the api `Authorized<P>` extractor consults it. Pure and total.

use crate::identity::{Permission, PermissionSet, UserRole};

/// The permissions granted to `role`. Buyers may view their own profile; sellers
/// additionally manage their store. Extend here as permissions are added.
pub fn permissions_for(role: UserRole) -> PermissionSet {
    match role {
        UserRole::Buyer => [
            Permission::ViewOwnProfile,
            Permission::UseContacts,
            Permission::ManageContactCircles,
            Permission::ManageNotificationSettings,
            Permission::ManageAddresses,
            Permission::ManageUserCategories,
            Permission::UseMessaging,
            Permission::UseWallet,
            Permission::UseCatalog,
            Permission::ManageOwnMedia,
            Permission::UseCalls,
            Permission::ManageOwnPrivacy,
        ]
        .into_iter()
        .collect(),
        UserRole::Seller => [
            Permission::ViewOwnProfile,
            Permission::ManageStore,
            Permission::UseContacts,
            Permission::ManageContactCircles,
            Permission::ManageNotificationSettings,
            Permission::ManageAddresses,
            Permission::ManageUserCategories,
            Permission::UseMessaging,
            Permission::UseWallet,
            Permission::UseCatalog,
            Permission::ManageOwnMedia,
            Permission::UseCalls,
            Permission::ManageOwnPrivacy,
        ]
        .into_iter()
        .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::identity::Permission;
    use proptest::prelude::*;

    #[test]
    fn buyer_has_only_view_own_profile() {
        let p = permissions_for(UserRole::Buyer);
        assert!(p.contains(Permission::ViewOwnProfile));
        assert!(!p.contains(Permission::ManageStore));
    }

    #[test]
    fn seller_has_view_and_manage_store() {
        let p = permissions_for(UserRole::Seller);
        assert!(p.contains(Permission::ViewOwnProfile));
        assert!(p.contains(Permission::ManageStore));
    }

    proptest! {
        #[test]
        fn every_role_can_manage_notification_settings(seller in proptest::bool::ANY) {
            let role = if seller { UserRole::Seller } else { UserRole::Buyer };
            prop_assert!(permissions_for(role).contains(Permission::ManageNotificationSettings));
        }

        #[test]
        fn every_role_can_view_own_profile(seller in proptest::bool::ANY) {
            let role = if seller { UserRole::Seller } else { UserRole::Buyer };
            prop_assert!(permissions_for(role).contains(Permission::ViewOwnProfile));
        }

        #[test]
        fn manage_store_implies_seller(seller in proptest::bool::ANY) {
            let role = if seller { UserRole::Seller } else { UserRole::Buyer };
            if permissions_for(role).contains(Permission::ManageStore) {
                prop_assert_eq!(role, UserRole::Seller);
            }
        }

        #[test]
        fn every_role_can_use_their_wallet(seller in proptest::bool::ANY) {
            // Holding money is not a commercial capability: a buyer who never
            // sells anything still needs to fund a wallet and pay from it.
            let role = if seller { UserRole::Seller } else { UserRole::Buyer };
            prop_assert!(permissions_for(role).contains(Permission::UseWallet));
        }

        #[test]
        fn every_role_can_use_contacts(seller in proptest::bool::ANY) {
            let role = if seller { UserRole::Seller } else { UserRole::Buyer };
            prop_assert!(permissions_for(role).contains(Permission::UseContacts));
        }

        #[test]
        fn every_role_can_manage_addresses(seller in proptest::bool::ANY) {
            let role = if seller { UserRole::Seller } else { UserRole::Buyer };
            prop_assert!(permissions_for(role).contains(Permission::ManageAddresses));
        }

        #[test]
        fn every_role_can_manage_user_categories(seller in proptest::bool::ANY) {
            let role = if seller { UserRole::Seller } else { UserRole::Buyer };
            prop_assert!(permissions_for(role).contains(Permission::ManageUserCategories));
        }

        #[test]
        fn every_role_can_manage_contact_circles(seller in proptest::bool::ANY) {
            let role = if seller { UserRole::Seller } else { UserRole::Buyer };
            prop_assert!(permissions_for(role).contains(Permission::ManageContactCircles));
        }

        #[test]
        fn every_role_can_use_messaging(seller in proptest::bool::ANY) {
            let role = if seller { UserRole::Seller } else { UserRole::Buyer };
            prop_assert!(permissions_for(role).contains(Permission::UseMessaging));
        }

        #[test]
        fn every_role_can_use_catalog(seller in proptest::bool::ANY) {
            let role = if seller { UserRole::Seller } else { UserRole::Buyer };
            prop_assert!(permissions_for(role).contains(Permission::UseCatalog));
        }

        #[test]
        fn every_role_can_manage_own_media(seller in proptest::bool::ANY) {
            let role = if seller { UserRole::Seller } else { UserRole::Buyer };
            prop_assert!(permissions_for(role).contains(Permission::ManageOwnMedia));
        }

        #[test]
        fn every_role_can_manage_own_privacy(seller in proptest::bool::ANY) {
            let role = if seller { UserRole::Seller } else { UserRole::Buyer };
            prop_assert!(permissions_for(role).contains(Permission::ManageOwnPrivacy));
        }

        #[test]
        fn every_role_can_use_calls(seller in proptest::bool::ANY) {
            let role = if seller { UserRole::Seller } else { UserRole::Buyer };
            prop_assert!(permissions_for(role).contains(Permission::UseCalls));
        }
    }
}

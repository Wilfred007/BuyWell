//! The admin authorization policy: [`admin_permissions_for`] maps an
//! [`AdminRole`] to the set of admin permissions it grants. This is the single
//! source of admin role→permission truth; the api `AdminAuthorized<P>` extractor
//! consults it. Pure and total.
//!
//! Deliberately separate from
//! [`permissions_for`](crate::identity::permissions_for), which maps user roles
//! to user permissions — the two principal kinds never share a permission set.

use crate::identity::{AdminPermission, AdminPermissionSet, AdminRole};

/// The admin permissions granted to `role`.
///
/// Every role can read its own admin profile. Only a superadmin may manage other
/// admins. The catalogue grows one permission per admin feature slice; each new
/// slice states in its own spec which roles hold the permission it adds, rather
/// than this function guessing.
pub fn admin_permissions_for(role: AdminRole) -> AdminPermissionSet {
    match role {
        AdminRole::Support | AdminRole::Finance => {
            [AdminPermission::ViewAdminProfile].into_iter().collect()
        }
        AdminRole::Ops => [
            AdminPermission::ViewAdminProfile,
            AdminPermission::ManageStoreCategories,
            AdminPermission::ViewPromotionLeaderboard,
        ]
        .into_iter()
        .collect(),
        AdminRole::SuperAdmin => [
            AdminPermission::ViewAdminProfile,
            AdminPermission::ManageAdmins,
            AdminPermission::ViewPromotionLeaderboard,
        ]
        .into_iter()
        .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// A proptest strategy over the four roles.
    fn any_role() -> impl Strategy<Value = AdminRole> {
        prop::sample::select(AdminRole::ALL.to_vec())
    }

    #[test]
    fn superadmin_may_manage_admins() {
        let p = admin_permissions_for(AdminRole::SuperAdmin);
        assert!(p.contains(AdminPermission::ManageAdmins));
        assert!(p.contains(AdminPermission::ViewAdminProfile));
    }

    #[test]
    fn non_superadmin_roles_may_not_manage_admins() {
        for role in [AdminRole::Support, AdminRole::Finance, AdminRole::Ops] {
            let p = admin_permissions_for(role);
            assert!(
                !p.contains(AdminPermission::ManageAdmins),
                "{} must not manage admins",
                role.as_str()
            );
        }
    }

    #[test]
    fn ops_may_manage_store_categories() {
        let p = admin_permissions_for(AdminRole::Ops);
        assert!(p.contains(AdminPermission::ManageStoreCategories));
    }

    #[test]
    fn non_ops_roles_may_not_manage_store_categories() {
        for role in [
            AdminRole::Support,
            AdminRole::Finance,
            AdminRole::SuperAdmin,
        ] {
            let p = admin_permissions_for(role);
            assert!(
                !p.contains(AdminPermission::ManageStoreCategories),
                "{} must not manage store categories",
                role.as_str()
            );
        }
    }

    #[test]
    fn ops_and_superadmin_may_view_the_promotion_leaderboard() {
        for role in [AdminRole::Ops, AdminRole::SuperAdmin] {
            let p = admin_permissions_for(role);
            assert!(
                p.contains(AdminPermission::ViewPromotionLeaderboard),
                "{} must view the promotion leaderboard",
                role.as_str()
            );
        }
    }

    #[test]
    fn support_and_finance_may_not_view_the_promotion_leaderboard() {
        for role in [AdminRole::Support, AdminRole::Finance] {
            let p = admin_permissions_for(role);
            assert!(
                !p.contains(AdminPermission::ViewPromotionLeaderboard),
                "{} must not view the promotion leaderboard",
                role.as_str()
            );
        }
    }

    proptest! {
        /// No role is powerless — an empty set would silently lock an admin out
        /// of every gated route.
        #[test]
        fn every_role_grants_at_least_view_admin_profile(role in any_role()) {
            let p = admin_permissions_for(role);
            prop_assert!(!p.is_empty());
            prop_assert!(p.contains(AdminPermission::ViewAdminProfile));
        }

        /// Privilege containment: holding ManageAdmins implies superadmin. This
        /// is the property that fails first if someone widens the matrix.
        #[test]
        fn manage_admins_implies_superadmin(role in any_role()) {
            if admin_permissions_for(role).contains(AdminPermission::ManageAdmins) {
                prop_assert_eq!(role, AdminRole::SuperAdmin);
            }
        }

        /// Privilege containment: holding ManageStoreCategories implies Ops.
        #[test]
        fn manage_store_categories_implies_ops(role in any_role()) {
            if admin_permissions_for(role).contains(AdminPermission::ManageStoreCategories) {
                prop_assert_eq!(role, AdminRole::Ops);
            }
        }

        /// The policy is total and deterministic.
        #[test]
        fn policy_is_deterministic(role in any_role()) {
            prop_assert_eq!(admin_permissions_for(role), admin_permissions_for(role));
        }
    }
}

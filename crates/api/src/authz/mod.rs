//! Compile-time-safe authorization. [`Authorized<P>`] is an extractor that only
//! its own `FromRequest` impl can construct (private fields); a handler obtains
//! one by naming it as an argument, which runs the permission check. A handler
//! that forgets to authorize therefore does not compile.
//!
//! `P` is a zero-sized [`RequiredPermission`] marker mapping onto a domain
//! [`Permission`]; the check consults the domain policy
//! [`permissions_for`](kudicall_domain::identity::permissions_for).

use std::future::{ready, Ready};
use std::marker::PhantomData;

use actix_web::{dev::Payload, FromRequest, HttpRequest};
use kudicall_common::{AdminId, UserId};
use kudicall_domain::identity::{
    admin_permissions_for, permissions_for, AdminPermission, AdminRole, Permission, UserRole,
};

use crate::error::ApiError;
use crate::extractor::admin_auth::AuthenticatedAdmin;
use crate::extractor::auth::AuthenticatedUser;

/// A permission a route requires, as a type-level marker. Each impl pins the one
/// domain [`Permission`] its marker stands for.
pub trait RequiredPermission {
    /// The domain permission this marker requires.
    const PERMISSION: Permission;
}

/// Marker: read one's own profile (every authenticated user holds it).
pub struct ViewOwnProfile;
impl RequiredPermission for ViewOwnProfile {
    const PERMISSION: Permission = Permission::ViewOwnProfile;
}

/// Marker: manage a storefront (sellers only).
pub struct ManageStore;
impl RequiredPermission for ManageStore {
    const PERMISSION: Permission = Permission::ManageStore;
}

/// Marker: sync/check phone contacts and manage discoverability (every role).
pub struct UseContacts;
impl RequiredPermission for UseContacts {
    const PERMISSION: Permission = Permission::UseContacts;
}

/// Marker: create and manage contact circles/groups (every role).
pub struct ManageContactCircles;
impl RequiredPermission for ManageContactCircles {
    const PERMISSION: Permission = Permission::ManageContactCircles;
}

/// Marker: register/list/unregister device tokens and manage notification
/// preferences (every role).
pub struct ManageNotificationSettings;
impl RequiredPermission for ManageNotificationSettings {
    const PERMISSION: Permission = Permission::ManageNotificationSettings;
}

/// Marker: create and manage one's own saved delivery addresses (every role).
pub struct ManageAddresses;
impl RequiredPermission for ManageAddresses {
    const PERMISSION: Permission = Permission::ManageAddresses;
}

/// Marker: create and manage one's own private categories (every role).
pub struct ManageUserCategories;
impl RequiredPermission for ManageUserCategories {
    const PERMISSION: Permission = Permission::ManageUserCategories;
}

/// Marker: read one's own balance and move one's own money (every role).
pub struct UseWallet;
impl RequiredPermission for UseWallet {
    const PERMISSION: Permission = Permission::UseWallet;
}

/// Marker: start conversations and send messages (every role).
pub struct UseMessaging;
impl RequiredPermission for UseMessaging {
    const PERMISSION: Permission = Permission::UseMessaging;
}

/// Marker: list keywords and manage one's own favourites (every role).
pub struct UseCatalog;
impl RequiredPermission for UseCatalog {
    const PERMISSION: Permission = Permission::UseCatalog;
}

/// Marker: place, receive, and manage calls (every role).
pub struct UseCalls;
impl RequiredPermission for UseCalls {
    const PERMISSION: Permission = Permission::UseCalls;
}

/// Marker: create, confirm, read, and delete one's own media objects (every
/// role).
pub struct ManageOwnMedia;
impl RequiredPermission for ManageOwnMedia {
    const PERMISSION: Permission = Permission::ManageOwnMedia;
}

/// Marker: block and unblock users and set one's own presence-sharing
/// preference (every role).
pub struct ManageOwnPrivacy;
impl RequiredPermission for ManageOwnPrivacy {
    const PERMISSION: Permission = Permission::ManageOwnPrivacy;
}

/// Proof that the request is authenticated **and** the principal holds
/// permission `P`. Constructible only by the `FromRequest` impl below.
pub struct Authorized<P: RequiredPermission> {
    actor: AuthenticatedUser,
    _marker: PhantomData<P>,
}

impl<P: RequiredPermission> Authorized<P> {
    /// The authenticated user's id.
    pub fn user_id(&self) -> UserId {
        self.actor.user_id
    }

    /// The authenticated user's coarse role.
    pub fn role(&self) -> UserRole {
        self.actor.role
    }

    /// Consume the guard and take the underlying principal.
    pub fn into_actor(self) -> AuthenticatedUser {
        self.actor
    }
}

impl<P: RequiredPermission> FromRequest for Authorized<P> {
    type Error = ApiError;
    type Future = Ready<Result<Self, ApiError>>;

    fn from_request(req: &HttpRequest, _payload: &mut Payload) -> Self::Future {
        // Authenticate first (401 on failure), then check the permission (403).
        let result = AuthenticatedUser::from_req(req).and_then(|actor| {
            if permissions_for(actor.role).contains(P::PERMISSION) {
                Ok(Authorized {
                    actor,
                    _marker: PhantomData,
                })
            } else {
                Err(ApiError::forbidden())
            }
        });
        ready(result)
    }
}

/// An **admin** permission a route requires, as a type-level marker. The admin
/// twin of [`RequiredPermission`]; a separate trait because admin capabilities
/// and user capabilities are disjoint by design — a user role can never satisfy
/// an admin permission, and the type system should say so.
pub trait RequiredAdminPermission {
    /// The domain admin permission this marker requires.
    const PERMISSION: AdminPermission;
}

/// Marker: read one's own admin account (every admin role holds it).
pub struct ViewAdminProfile;
impl RequiredAdminPermission for ViewAdminProfile {
    const PERMISSION: AdminPermission = AdminPermission::ViewAdminProfile;
}

/// Marker: create, retire, and re-role other administrators (superadmin only).
pub struct ManageAdmins;
impl RequiredAdminPermission for ManageAdmins {
    const PERMISSION: AdminPermission = AdminPermission::ManageAdmins;
}

/// Marker: create, rename, deactivate, and delete the shared store-taxonomy
/// categories (Ops only).
pub struct ManageStoreCategories;
impl RequiredAdminPermission for ManageStoreCategories {
    const PERMISSION: AdminPermission = AdminPermission::ManageStoreCategories;
}

/// Marker: read the promotion activity leaderboard (Ops and SuperAdmin).
pub struct ViewPromotionLeaderboard;
impl RequiredAdminPermission for ViewPromotionLeaderboard {
    const PERMISSION: AdminPermission = AdminPermission::ViewPromotionLeaderboard;
}

/// Proof that the request carries a valid admin access token **and** that the
/// admin holds permission `P`. Constructible only by the `FromRequest` impl
/// below, so a handler that forgets to authorize does not compile.
///
/// This replaces the earlier coarse `AdminAccess` gate, which admitted any valid
/// admin to any admin route. Naming a permission is now mandatory.
pub struct AdminAuthorized<P: RequiredAdminPermission> {
    admin: AuthenticatedAdmin,
    _marker: PhantomData<P>,
}

impl<P: RequiredAdminPermission> AdminAuthorized<P> {
    /// The authenticated admin's id.
    pub fn admin_id(&self) -> AdminId {
        self.admin.admin_id
    }

    /// The authenticated admin's role.
    pub fn role(&self) -> AdminRole {
        self.admin.role
    }

    /// Consume the guard and take the underlying admin principal.
    pub fn into_actor(self) -> AuthenticatedAdmin {
        self.admin
    }
}

impl<P: RequiredAdminPermission> FromRequest for AdminAuthorized<P> {
    type Error = ApiError;
    type Future = Ready<Result<Self, ApiError>>;

    fn from_request(req: &HttpRequest, _payload: &mut Payload) -> Self::Future {
        // Authenticate first (401 on failure), then check the permission (403) —
        // the same two-stage order as `Authorized<P>`, so an anonymous caller
        // never learns whether the permission exists.
        let result = AuthenticatedAdmin::from_req(req).and_then(|admin| {
            if admin_permissions_for(admin.role).contains(P::PERMISSION) {
                Ok(AdminAuthorized {
                    admin,
                    _marker: PhantomData,
                })
            } else {
                Err(ApiError::forbidden())
            }
        });
        ready(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::{test, web, App, HttpResponse};
    use kudicall_common::{AdminId, UserId};
    use kudicall_domain::error::DomainError;
    use kudicall_domain::identity::{
        AccessTokenVerifier, AdminAccessTokenVerifier, UserRole, VerifiedAccess,
        VerifiedAdminAccess,
    };
    use std::sync::Arc;

    struct FakeVerifier;
    impl AccessTokenVerifier for FakeVerifier {
        fn verify(&self, token: &str) -> Result<VerifiedAccess, DomainError> {
            match token {
                "buyer" => Ok(VerifiedAccess {
                    user_id: UserId::generate(),
                    role: UserRole::Buyer,
                }),
                "seller" => Ok(VerifiedAccess {
                    user_id: UserId::generate(),
                    role: UserRole::Seller,
                }),
                _ => Err(DomainError::InvalidAccessToken),
            }
        }
    }

    fn verifier() -> web::Data<Arc<dyn AccessTokenVerifier>> {
        web::Data::new(Arc::new(FakeVerifier) as Arc<dyn AccessTokenVerifier>)
    }

    async fn view(_a: Authorized<ViewOwnProfile>) -> HttpResponse {
        HttpResponse::Ok().finish()
    }
    async fn store(_a: Authorized<ManageStore>) -> HttpResponse {
        HttpResponse::Ok().finish()
    }
    async fn use_contacts(_a: Authorized<UseContacts>) -> HttpResponse {
        HttpResponse::Ok().finish()
    }
    async fn manage_circles(_a: Authorized<ManageContactCircles>) -> HttpResponse {
        HttpResponse::Ok().finish()
    }
    async fn manage_notifications(_a: Authorized<ManageNotificationSettings>) -> HttpResponse {
        HttpResponse::Ok().finish()
    }
    async fn manage_addresses(_a: Authorized<ManageAddresses>) -> HttpResponse {
        HttpResponse::Ok().finish()
    }
    async fn use_messaging(_a: Authorized<UseMessaging>) -> HttpResponse {
        HttpResponse::Ok().finish()
    }

    /// Build the five-route service fresh and return the status of one
    /// request. Building inline avoids spelling out actix's
    /// `ServiceFactory` bound.
    async fn status(uri: &str, token: Option<&str>) -> u16 {
        let srv = test::init_service(
            App::new()
                .app_data(verifier())
                .route("/view", web::get().to(view))
                .route("/store", web::get().to(store))
                .route("/contacts", web::get().to(use_contacts))
                .route("/circles", web::get().to(manage_circles))
                .route("/notifications", web::get().to(manage_notifications))
                .route("/addresses", web::get().to(manage_addresses))
                .route("/messaging", web::get().to(use_messaging)),
        )
        .await;
        let mut req = test::TestRequest::get().uri(uri);
        if let Some(t) = token {
            req = req.insert_header(("Authorization", format!("Bearer {t}")));
        }
        test::call_service(&srv, req.to_request())
            .await
            .status()
            .as_u16()
    }

    #[actix_web::test]
    async fn buyer_may_view_own_profile() {
        assert_eq!(status("/view", Some("buyer")).await, 200);
    }

    #[actix_web::test]
    async fn seller_may_manage_store() {
        assert_eq!(status("/store", Some("seller")).await, 200);
    }

    #[actix_web::test]
    async fn buyer_is_forbidden_from_manage_store() {
        assert_eq!(status("/store", Some("buyer")).await, 403);
    }

    #[actix_web::test]
    async fn buyer_may_use_contacts_and_manage_circles() {
        assert_eq!(status("/contacts", Some("buyer")).await, 200);
        assert_eq!(status("/circles", Some("buyer")).await, 200);
    }

    #[actix_web::test]
    async fn seller_may_use_contacts_and_manage_circles() {
        assert_eq!(status("/contacts", Some("seller")).await, 200);
        assert_eq!(status("/circles", Some("seller")).await, 200);
    }

    #[actix_web::test]
    async fn buyer_and_seller_may_manage_notification_settings() {
        assert_eq!(status("/notifications", Some("buyer")).await, 200);
        assert_eq!(status("/notifications", Some("seller")).await, 200);
    }

    #[actix_web::test]
    async fn buyer_and_seller_may_manage_addresses() {
        assert_eq!(status("/addresses", Some("buyer")).await, 200);
        assert_eq!(status("/addresses", Some("seller")).await, 200);
    }

    #[actix_web::test]
    async fn buyer_and_seller_may_use_messaging() {
        assert_eq!(status("/messaging", Some("buyer")).await, 200);
        assert_eq!(status("/messaging", Some("seller")).await, 200);
    }

    #[actix_web::test]
    async fn missing_token_is_401_before_any_permission_check() {
        assert_eq!(status("/store", None).await, 401);
    }

    /// Tests for [`AdminAuthorized<P>`], the permission-parameterised admin
    /// gate that replaced the coarse `AdminAccess`. Nested so its test names
    /// can mirror the user-side names above (`missing_token_is_401…`) without
    /// colliding in the same module.
    mod admin_authz {
        use super::*;

        struct FakeAdminVerifier;
        impl AdminAccessTokenVerifier for FakeAdminVerifier {
            fn verify(&self, token: &str) -> Result<VerifiedAdminAccess, DomainError> {
                let role = match token {
                    "superadmin" => AdminRole::SuperAdmin,
                    "support" => AdminRole::Support,
                    "finance" => AdminRole::Finance,
                    "ops" => AdminRole::Ops,
                    _ => return Err(DomainError::InvalidAccessToken),
                };
                Ok(VerifiedAdminAccess {
                    admin_id: AdminId::generate(),
                    role,
                })
            }
        }

        async fn admin_view(_a: AdminAuthorized<ViewAdminProfile>) -> HttpResponse {
            HttpResponse::Ok().finish()
        }
        async fn admin_manage(_a: AdminAuthorized<ManageAdmins>) -> HttpResponse {
            HttpResponse::Ok().finish()
        }

        /// Build the two gated admin routes fresh and return the status of one
        /// request. Building inline avoids spelling out actix's
        /// `ServiceFactory` bound.
        async fn admin_status(uri: &str, token: Option<&str>) -> u16 {
            let verifier: web::Data<Arc<dyn AdminAccessTokenVerifier>> =
                web::Data::new(Arc::new(FakeAdminVerifier) as Arc<dyn AdminAccessTokenVerifier>);
            let srv = test::init_service(
                App::new()
                    .app_data(verifier)
                    .route("/admin/view", web::get().to(admin_view))
                    .route("/admin/manage", web::get().to(admin_manage)),
            )
            .await;
            let mut req = test::TestRequest::get().uri(uri);
            if let Some(t) = token {
                req = req.insert_header(("Authorization", format!("Bearer {t}")));
            }
            test::call_service(&srv, req.to_request())
                .await
                .status()
                .as_u16()
        }

        #[actix_web::test]
        async fn admin_authorized_admits_a_role_that_holds_the_permission() {
            assert_eq!(admin_status("/admin/view", Some("superadmin")).await, 200);
            assert_eq!(admin_status("/admin/view", Some("support")).await, 200);
        }

        #[actix_web::test]
        async fn admin_authorized_forbids_a_role_that_lacks_the_permission() {
            for token in ["support", "finance", "ops"] {
                assert_eq!(
                    admin_status("/admin/manage", Some(token)).await,
                    403,
                    "{token} must not be able to manage admins"
                );
            }
        }

        #[actix_web::test]
        async fn superadmin_may_manage_admins() {
            assert_eq!(admin_status("/admin/manage", Some("superadmin")).await, 200);
        }

        #[actix_web::test]
        async fn missing_token_is_401_before_any_permission_check() {
            assert_eq!(admin_status("/admin/manage", None).await, 401);
        }

        #[actix_web::test]
        async fn a_user_token_is_not_an_admin_token() {
            // "buyer" is a valid *user*-role token for `Authorized<P>` above,
            // but the admin verifier does not recognise it at all — a user
            // token is not merely under-permissioned, it is not an admin
            // token, so this is 401, not 403.
            assert_eq!(admin_status("/admin/view", Some("buyer")).await, 401);
        }
    }
}

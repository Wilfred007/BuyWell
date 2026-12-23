//! The admin-facing OpenAPI document. A **separate** document from
//! [`UserApiDoc`](crate::openapi::UserApiDoc) — the two never merge, so the user
//! spec does not disclose the admin surface. Served at
//! `/api-docs/admin.json` + `/docs/admin` and gated in production (§7.4).

use crate::error::{ApiError, ErrorCode, FieldError};
use crate::openapi::{tags, BearerAuthAddon};
use utoipa::OpenApi;

/// The internal API document served to the admin panel. Not for public
/// distribution.
#[derive(OpenApi)]
#[openapi(
    info(
        title = "KudiCall Admin API",
        version = "1.0.0",
        description = "Internal API for the KudiCall admin panel. Not for public distribution."
    ),
    paths(
        crate::admin::auth::handlers::admin_login_handler,
        crate::admin::auth::handlers::admin_verify_handler,
        crate::admin::auth::handlers::admin_refresh_handler,
        crate::admin::auth::handlers::admin_logout_handler,
        crate::admin::auth::handlers::admin_logout_all_handler,
        crate::admin::auth::handlers::admin_me_handler,
        crate::admin::store_category::handlers::create_store_category_handler,
        crate::admin::store_category::handlers::list_store_categories_handler,
        crate::admin::store_category::handlers::update_store_category_handler,
        crate::admin::store_category::handlers::delete_store_category_handler,
        crate::admin::promotion::handlers::get_promotion_leaderboard_handler,
    ),
    components(schemas(
        ApiError,
        ErrorCode,
        FieldError,
        crate::admin::auth::dto::AdminLoginRequest,
        crate::admin::auth::dto::AdminLoginResponse,
        crate::admin::auth::dto::AdminVerifyRequest,
        crate::admin::auth::dto::AdminTokenResponse,
        crate::admin::auth::dto::AdminDto,
        crate::admin::auth::dto::AdminRefreshRequest,
        crate::admin::auth::dto::AdminTokenPairResponse,
        crate::admin::auth::dto::AdminLogoutRequest,
        crate::admin::auth::dto::AdminLogoutResponse,
        crate::admin::auth::dto::AdminMeResponse,
        crate::admin::store_category::dto::CreateStoreCategoryRequest,
        crate::admin::store_category::dto::StoreCategoryResponse,
        crate::admin::store_category::dto::ListStoreCategoriesResponse,
        crate::admin::store_category::dto::UpdateStoreCategoryRequest,
        crate::admin::store_category::dto::DeleteStoreCategoryResponse,
        crate::admin::promotion::dto::LeaderboardEntryResponse,
        crate::admin::promotion::dto::PromotionLeaderboardResponse,
    )),
    tags(
        (name = tags::ADMIN_AUTH, description = "Admin login, second-factor verification, and tokens."),
        (name = tags::ADMIN_MODERATION, description = "Content and listing moderation."),
        (name = tags::ADMIN_ANALYTICS, description = "Platform metrics and reporting.")
    ),
    modifiers(&BearerAuthAddon)
)]
pub struct AdminApiDoc;

#[cfg(test)]
mod tests {
    use super::*;
    use utoipa::OpenApi;

    #[test]
    fn admin_doc_builds_and_lists_admin_auth_endpoints() {
        let json = AdminApiDoc::openapi().to_json().unwrap();
        assert!(json.contains("/v1/admin/auth/login"));
        assert!(json.contains("/v1/admin/auth/verify"));
        assert!(json.contains("AdminTokenResponse"));
        assert!(json.contains("Admin · Auth"));
    }

    #[test]
    fn admin_doc_does_not_leak_the_user_surface() {
        // The admin spec must not disclose user endpoints (§7.1).
        let json = AdminApiDoc::openapi().to_json().unwrap();
        assert!(!json.contains("/v1/auth/request-otp"));
        assert!(!json.contains("/v1/auth/verify-otp"));
    }

    #[test]
    fn admin_doc_lists_the_session_endpoints() {
        let json = AdminApiDoc::openapi().to_json().unwrap();
        for p in [
            "/v1/admin/auth/refresh",
            "/v1/admin/auth/logout",
            "/v1/admin/auth/logout-all",
            "/v1/admin/auth/me",
        ] {
            assert!(json.contains(p), "admin doc must list {p}");
        }
    }
}

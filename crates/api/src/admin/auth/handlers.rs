//! The admin auth handlers: 2FA sign-in (`login` step 1, `verify` step 2),
//! session maintenance (`refresh`, `logout`, `logout-all`), and the gated
//! `me`. `login`/`verify`/`refresh`/`logout`/`logout-all` are public (no
//! bearer — each is authenticated by the credential or token it presents, not
//! by an existing session); `me` requires `AdminAuthorized<ViewAdminProfile>`.
//! All are thin: extract a validated DTO, convert to a command, run one use
//! case, convert the result. Listed only in the `AdminApiDoc`, never the user
//! document.

use std::sync::Arc;

use actix_web::web;
use kudicall_app::identity::admin_login::AdminLogin;
use kudicall_app::identity::admin_logout::{AdminLogout, AdminLogoutAll};
use kudicall_app::identity::admin_refresh_session::AdminRefreshSession;
use kudicall_app::identity::admin_verify_otp::AdminVerifyOtp;
use kudicall_domain::identity::admin_permissions_for;

use crate::admin::auth::dto::{
    AdminLoginRequest, AdminLoginResponse, AdminLogoutRequest, AdminLogoutResponse,
    AdminMeResponse, AdminRefreshRequest, AdminTokenPairResponse, AdminTokenResponse,
    AdminVerifyRequest,
};
use crate::authz::{AdminAuthorized, ViewAdminProfile};
use crate::error::ApiError;
use crate::extractor::ValidatedJson;
use crate::openapi::tags;

/// Admin login (step 1 of 2FA).
///
/// Verifies the email + password and, on success, emails a one-time code. The
/// response is uniform regardless of whether the email exists, the password
/// matched, or the account is locked — it never reveals which. Public.
#[utoipa::path(
    post,
    path = "/v1/admin/auth/login",
    tag = tags::ADMIN_AUTH,
    request_body = AdminLoginRequest,
    responses(
        (status = 202, description = "If the credentials are valid, a code has been emailed", body = AdminLoginResponse),
        (status = 422, description = "Malformed request", body = ApiError),
        (status = 502, description = "The verification email could not be delivered", body = ApiError),
    ),
)]
pub async fn admin_login_handler(
    body: ValidatedJson<AdminLoginRequest>,
    uc: web::Data<Arc<AdminLogin>>,
) -> Result<AdminLoginResponse, ApiError> {
    uc.execute(body.into_inner().into()).await?;
    Ok(AdminLoginResponse::accepted())
}

/// Admin verify (step 2 of 2FA).
///
/// Verifies the emailed OTP and, on success, opens an admin session and returns
/// an access + refresh pair (`role=admin`). A wrong/expired/consumed code or an
/// unknown challenge returns a uniform 401. Public.
#[utoipa::path(
    post,
    path = "/v1/admin/auth/verify",
    tag = tags::ADMIN_AUTH,
    request_body = AdminVerifyRequest,
    responses(
        (status = 200, description = "Verified; admin tokens issued", body = AdminTokenResponse),
        (status = 401, description = "Invalid or expired code", body = ApiError),
        (status = 422, description = "Malformed request", body = ApiError),
        (status = 429, description = "Too many incorrect attempts", body = ApiError),
    ),
)]
pub async fn admin_verify_handler(
    body: ValidatedJson<AdminVerifyRequest>,
    uc: web::Data<Arc<AdminVerifyOtp>>,
) -> Result<web::Json<AdminTokenResponse>, ApiError> {
    let result = uc.execute(body.into_inner().into()).await?;
    Ok(web::Json(result.into()))
}

/// Refresh an admin session.
///
/// Exchanges a valid admin refresh token for a new access token and a rotated
/// refresh token. Replaying a rotated token is detected as theft and revokes the
/// whole session family. Public — authenticated by the refresh token itself.
#[utoipa::path(
    post,
    path = "/v1/admin/auth/refresh",
    tag = tags::ADMIN_AUTH,
    request_body = AdminRefreshRequest,
    responses(
        (status = 200, description = "New admin access and refresh tokens", body = AdminTokenPairResponse),
        (status = 401, description = "Refresh token invalid, expired, revoked, replayed, or the admin is no longer active", body = ApiError),
        (status = 422, description = "Malformed request", body = ApiError),
    ),
)]
pub async fn admin_refresh_handler(
    body: ValidatedJson<AdminRefreshRequest>,
    uc: web::Data<Arc<AdminRefreshSession>>,
) -> Result<web::Json<AdminTokenPairResponse>, ApiError> {
    let result = uc.execute(body.into_inner().into()).await?;
    Ok(web::Json(result.into()))
}

/// Log out of the current admin session.
///
/// Revokes the admin session behind the presented refresh token. Idempotent —
/// an unknown or already-revoked token still returns success. Public —
/// authenticated by the refresh token itself.
#[utoipa::path(
    post,
    path = "/v1/admin/auth/logout",
    tag = tags::ADMIN_AUTH,
    request_body = AdminLogoutRequest,
    responses(
        (status = 200, description = "Session revoked (idempotent)", body = AdminLogoutResponse),
        (status = 422, description = "Malformed request", body = ApiError),
    ),
)]
pub async fn admin_logout_handler(
    body: ValidatedJson<AdminLogoutRequest>,
    uc: web::Data<Arc<AdminLogout>>,
) -> Result<web::Json<AdminLogoutResponse>, ApiError> {
    uc.execute(body.into_inner().into()).await?;
    Ok(web::Json(AdminLogoutResponse { success: true }))
}

/// Log out of all admin sessions.
///
/// Revokes every session belonging to the refresh token's admin. Idempotent.
/// Public — authenticated by the refresh token itself.
#[utoipa::path(
    post,
    path = "/v1/admin/auth/logout-all",
    tag = tags::ADMIN_AUTH,
    request_body = AdminLogoutRequest,
    responses(
        (status = 200, description = "All admin sessions revoked (idempotent)", body = AdminLogoutResponse),
        (status = 422, description = "Malformed request", body = ApiError),
    ),
)]
pub async fn admin_logout_all_handler(
    body: ValidatedJson<AdminLogoutRequest>,
    uc: web::Data<Arc<AdminLogoutAll>>,
) -> Result<web::Json<AdminLogoutResponse>, ApiError> {
    uc.execute(body.into_inner().into()).await?;
    Ok(web::Json(AdminLogoutResponse { success: true }))
}

/// The authenticated admin.
///
/// Returns the caller's id, role, and the permissions the role grants, taken
/// from the verified admin access token. Requires the `view_admin_profile`
/// permission, which every admin role holds.
#[utoipa::path(
    get,
    path = "/v1/admin/auth/me",
    tag = tags::ADMIN_AUTH,
    responses(
        (status = 200, description = "The authenticated admin", body = AdminMeResponse),
        (status = 401, description = "Missing or invalid admin access token", body = ApiError),
        (status = 403, description = "Authenticated but not permitted", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn admin_me_handler(
    actor: AdminAuthorized<ViewAdminProfile>,
) -> Result<web::Json<AdminMeResponse>, ApiError> {
    let mut permissions: Vec<String> = admin_permissions_for(actor.role())
        .iter()
        .map(|p| p.as_str().to_string())
        .collect();
    permissions.sort();
    Ok(web::Json(AdminMeResponse {
        id: actor.admin_id().to_string(),
        role: actor.role().as_str().to_string(),
        permissions,
    }))
}

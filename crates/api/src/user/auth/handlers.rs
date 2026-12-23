//! The phone→OTP auth handlers. Both are public (no bearer) and thin: extract a
//! validated DTO, convert to a command, run one use case, convert the result.

use std::sync::Arc;

use actix_web::web;
use kudicall_app::identity::logout::{Logout, LogoutAll};
use kudicall_app::identity::refresh_session::RefreshSession;
use kudicall_app::identity::request_otp::RequestOtp;
use kudicall_app::identity::verify_otp::VerifyOtp;

use crate::authz::{Authorized, ViewOwnProfile};
use crate::error::ApiError;
use crate::extractor::ValidatedJson;
use crate::openapi::tags;
use crate::user::auth::dto::{
    LogoutRequest, LogoutResponse, MeResponse, RefreshRequest, RequestOtpRequest,
    RequestOtpResponse, TokenPairResponse, VerifyOtpRequest, VerifyOtpResponse,
};

/// Request an OTP.
///
/// Sends a one-time code to the phone number over SMS and returns the challenge
/// to answer. Public and rate-limited.
#[utoipa::path(
    post,
    path = "/v1/auth/request-otp",
    tag = tags::AUTH,
    request_body = RequestOtpRequest,
    responses(
        (status = 200, description = "Code sent; answer this challenge", body = RequestOtpResponse),
        (status = 422, description = "Invalid phone number", body = ApiError),
        (status = 429, description = "Too many requests for this phone", body = ApiError),
        (status = 502, description = "SMS provider could not deliver the code", body = ApiError),
    ),
)]
pub async fn request_otp_handler(
    body: ValidatedJson<RequestOtpRequest>,
    uc: web::Data<Arc<RequestOtp>>,
) -> Result<web::Json<RequestOtpResponse>, ApiError> {
    let result = uc.execute(body.into_inner().into()).await?;
    Ok(web::Json(result.into()))
}

/// Verify an OTP.
///
/// Verifies the code, registers the user on first use or logs them in, and
/// returns an access token. Public.
#[utoipa::path(
    post,
    path = "/v1/auth/verify-otp",
    tag = tags::AUTH,
    request_body = VerifyOtpRequest,
    responses(
        (status = 200, description = "Verified; access token issued", body = VerifyOtpResponse),
        (status = 401, description = "Invalid or expired code", body = ApiError),
        (status = 422, description = "Malformed request", body = ApiError),
        (status = 429, description = "Too many incorrect attempts", body = ApiError),
    ),
)]
pub async fn verify_otp_handler(
    body: ValidatedJson<VerifyOtpRequest>,
    uc: web::Data<Arc<VerifyOtp>>,
) -> Result<web::Json<VerifyOtpResponse>, ApiError> {
    let cmd = body.into_inner().try_into()?;
    let result = uc.execute(cmd).await?;
    Ok(web::Json(result.into()))
}

/// Refresh a session.
///
/// Exchanges a valid refresh token for a new access token and a rotated refresh
/// token. Replaying a rotated token is detected as theft and revokes the whole
/// session family. Public — authenticated by the refresh token itself.
#[utoipa::path(
    post,
    path = "/v1/auth/refresh",
    tag = tags::AUTH,
    request_body = RefreshRequest,
    responses(
        (status = 200, description = "New access and refresh tokens", body = TokenPairResponse),
        (status = 401, description = "Refresh token invalid, expired, revoked, or replayed", body = ApiError),
        (status = 422, description = "Malformed request", body = ApiError),
    ),
)]
pub async fn refresh_handler(
    body: ValidatedJson<RefreshRequest>,
    uc: web::Data<Arc<RefreshSession>>,
) -> Result<web::Json<TokenPairResponse>, ApiError> {
    let result = uc.execute(body.into_inner().into()).await?;
    Ok(web::Json(result.into()))
}

/// Log out of the current session.
///
/// Revokes the session behind the presented refresh token. Idempotent — an
/// unknown or already-revoked token still returns success. Public.
#[utoipa::path(
    post,
    path = "/v1/auth/logout",
    tag = tags::AUTH,
    request_body = LogoutRequest,
    responses(
        (status = 200, description = "Session revoked (idempotent)", body = LogoutResponse),
        (status = 422, description = "Malformed request", body = ApiError),
    ),
)]
pub async fn logout_handler(
    body: ValidatedJson<LogoutRequest>,
    uc: web::Data<Arc<Logout>>,
) -> Result<web::Json<LogoutResponse>, ApiError> {
    uc.execute(body.into_inner().into()).await?;
    Ok(web::Json(LogoutResponse { success: true }))
}

/// Log out of all sessions.
///
/// Revokes every session belonging to the refresh token's user. Idempotent.
/// Public.
#[utoipa::path(
    post,
    path = "/v1/auth/logout-all",
    tag = tags::AUTH,
    request_body = LogoutRequest,
    responses(
        (status = 200, description = "All sessions revoked (idempotent)", body = LogoutResponse),
        (status = 422, description = "Malformed request", body = ApiError),
    ),
)]
pub async fn logout_all_handler(
    body: ValidatedJson<LogoutRequest>,
    uc: web::Data<Arc<LogoutAll>>,
) -> Result<web::Json<LogoutResponse>, ApiError> {
    uc.execute(body.into_inner().into()).await?;
    Ok(web::Json(LogoutResponse { success: true }))
}

/// The authenticated user.
///
/// Returns the caller's id and role, taken from the verified access token.
/// Requires a valid bearer token and the `view_own_profile` permission (held by
/// every role).
#[utoipa::path(
    get,
    path = "/v1/auth/me",
    tag = tags::AUTH,
    responses(
        (status = 200, description = "The authenticated user", body = MeResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Authenticated but not permitted", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn me_handler(
    actor: Authorized<ViewOwnProfile>,
) -> Result<web::Json<MeResponse>, ApiError> {
    Ok(web::Json(MeResponse {
        id: actor.user_id().to_string(),
        role: actor.role().as_str().to_string(),
    }))
}

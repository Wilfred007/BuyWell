//! The transaction-PIN handlers under `/v1/user/pin`. All are authenticated and
//! thin: extract a validated DTO, run one use case, return. They are gated on
//! `Authorized<ViewOwnProfile>` (held by every role) because a PIN acts only on
//! the caller's own account. The reset routes need a signed-in user on purpose:
//! the code is sent to the account's own phone, never a number the caller names.

use std::sync::Arc;

use actix_web::web;
use kudicall_app::identity::pin::{
    RequestPinReset, RequestPinResetCommand, ResetPin, SetPin, VerifyPin, VerifyPinReset,
};

use crate::authz::{Authorized, ViewOwnProfile};
use crate::error::ApiError;
use crate::extractor::ValidatedJson;
use crate::openapi::tags;
use crate::user::pin::dto::{
    PinOkResponse, RequestPinResetResponse, ResetPinRequest, SetPinRequest, VerifyPinRequest,
    VerifyPinResetRequest,
};

/// Set the transaction PIN.
///
/// Chooses the caller's first six-digit PIN. Refuses if a PIN already exists;
/// changing one goes through the reset routes.
#[utoipa::path(
    post,
    path = "/v1/user/pin",
    tag = tags::PROFILE,
    request_body = SetPinRequest,
    responses(
        (status = 200, description = "PIN set", body = PinOkResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 409, description = "A PIN is already set (pin.already_set)", body = ApiError),
        (status = 422, description = "Not exactly six digits (pin.invalid)", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn set_pin_handler(
    actor: Authorized<ViewOwnProfile>,
    body: ValidatedJson<SetPinRequest>,
    uc: web::Data<Arc<SetPin>>,
) -> Result<web::Json<PinOkResponse>, ApiError> {
    uc.execute(body.into_inner().into_command(actor.user_id()))
        .await?;
    Ok(web::Json(PinOkResponse { success: true }))
}

/// Verify the transaction PIN.
///
/// Checks the caller's PIN. After five wrong attempts the PIN locks for 15
/// minutes. A wrong PIN is a 403, never a 401, so clients do not mistake it for
/// an expired session.
#[utoipa::path(
    post,
    path = "/v1/user/pin/verify",
    tag = tags::PROFILE,
    request_body = VerifyPinRequest,
    responses(
        (status = 200, description = "PIN is correct", body = PinOkResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Wrong PIN (pin.incorrect)", body = ApiError),
        (status = 409, description = "No PIN set yet (pin.not_set)", body = ApiError),
        (status = 422, description = "Malformed PIN (pin.invalid); not counted as an attempt", body = ApiError),
        (status = 429, description = "Locked after too many wrong PINs (pin.locked)", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn verify_pin_handler(
    actor: Authorized<ViewOwnProfile>,
    body: ValidatedJson<VerifyPinRequest>,
    uc: web::Data<Arc<VerifyPin>>,
) -> Result<web::Json<PinOkResponse>, ApiError> {
    uc.execute(body.into_inner().into_command(actor.user_id()))
        .await?;
    Ok(web::Json(PinOkResponse { success: true }))
}

/// Request a PIN reset code.
///
/// Sends a one-time code by SMS to the caller's own phone. Rate-limited.
#[utoipa::path(
    post,
    path = "/v1/user/pin/reset/request",
    tag = tags::PROFILE,
    responses(
        (status = 200, description = "Code sent; answer this challenge", body = RequestPinResetResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 409, description = "No PIN set, nothing to reset (pin.not_set)", body = ApiError),
        (status = 429, description = "Too many requests for this phone", body = ApiError),
        (status = 502, description = "SMS provider could not deliver the code", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn request_pin_reset_handler(
    actor: Authorized<ViewOwnProfile>,
    uc: web::Data<Arc<RequestPinReset>>,
) -> Result<web::Json<RequestPinResetResponse>, ApiError> {
    let result = uc
        .execute(RequestPinResetCommand {
            user_id: actor.user_id(),
        })
        .await?;
    Ok(web::Json(result.into()))
}

/// Verify a PIN reset code.
///
/// Checks the SMS code. On success the caller has five minutes to choose a new
/// PIN at `/v1/user/pin/reset`; the window is single-use.
#[utoipa::path(
    post,
    path = "/v1/user/pin/reset/verify",
    tag = tags::PROFILE,
    request_body = VerifyPinResetRequest,
    responses(
        (status = 200, description = "Code accepted; reset window open", body = PinOkResponse),
        (status = 401, description = "Missing or invalid access token, or wrong/expired/unknown code", body = ApiError),
        (status = 422, description = "Malformed request", body = ApiError),
        (status = 429, description = "Too many incorrect attempts on this code", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn verify_pin_reset_handler(
    actor: Authorized<ViewOwnProfile>,
    body: ValidatedJson<VerifyPinResetRequest>,
    uc: web::Data<Arc<VerifyPinReset>>,
) -> Result<web::Json<PinOkResponse>, ApiError> {
    let cmd = body.into_inner().try_into_command(actor.user_id())?;
    uc.execute(cmd).await?;
    Ok(web::Json(PinOkResponse { success: true }))
}

/// Reset the transaction PIN.
///
/// Replaces the PIN with a new six-digit one. Requires a verified reset code
/// from the last five minutes; one code allows one change. Clears any lockout.
#[utoipa::path(
    post,
    path = "/v1/user/pin/reset",
    tag = tags::PROFILE,
    request_body = ResetPinRequest,
    responses(
        (status = 200, description = "PIN replaced", body = PinOkResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "No verified reset code, or it expired (pin.reset_not_authorized)", body = ApiError),
        (status = 422, description = "Not exactly six digits (pin.invalid)", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn reset_pin_handler(
    actor: Authorized<ViewOwnProfile>,
    body: ValidatedJson<ResetPinRequest>,
    uc: web::Data<Arc<ResetPin>>,
) -> Result<web::Json<PinOkResponse>, ApiError> {
    uc.execute(body.into_inner().into_command(actor.user_id()))
        .await?;
    Ok(web::Json(PinOkResponse { success: true }))
}

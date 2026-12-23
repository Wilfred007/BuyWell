//! Request/response DTOs for the phone→OTP auth endpoints. Money-free. Every
//! field carries a doc comment and a realistic example; conversions to/from the
//! use-case commands/results live here (blocks mass-assignment, OWASP API3).

use crate::error::ApiError;
use kudicall_app::identity::logout::LogoutCommand;
use kudicall_app::identity::refresh_session::{RefreshSessionCommand, RefreshSessionResult};
use kudicall_app::identity::request_otp::{RequestOtpCommand, RequestOtpResult};
use kudicall_app::identity::verify_otp::{VerifyOtpCommand, VerifyOtpResult};
use kudicall_common::OtpChallengeId;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use validator::Validate;

/// Request a one-time code for a phone number.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct RequestOtpRequest {
    /// Phone number in E.164 form.
    #[schema(example = "+2348012345678")]
    #[validate(length(min = 8, max = 20))]
    pub phone: String,
}

/// The challenge to answer, and how long the code is valid.
#[derive(Debug, Serialize, ToSchema)]
pub struct RequestOtpResponse {
    /// Identifier to send back to `verify-otp`.
    #[schema(example = "3f2504e0-4f89-41d3-9a0c-0305e82c3301")]
    pub challenge_id: String,
    /// Seconds until the code expires.
    #[schema(example = 300)]
    pub expires_in_secs: i64,
}

/// Verify a code against a challenge.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct VerifyOtpRequest {
    /// Phone number in E.164 form (must match the request).
    #[schema(example = "+2348012345678")]
    #[validate(length(min = 8, max = 20))]
    pub phone: String,
    /// The six-digit code the user received.
    #[schema(example = "424242")]
    #[validate(length(equal = 6))]
    pub code: String,
    /// The `challenge_id` returned by `request-otp`.
    #[schema(example = "3f2504e0-4f89-41d3-9a0c-0305e82c3301")]
    pub challenge_id: String,
}

/// The authenticated user (minimal for slice A).
#[derive(Debug, Serialize, ToSchema)]
pub struct UserDto {
    /// The user's unique id.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    /// The verified phone number.
    #[schema(example = "+2348012345678")]
    pub phone: String,
    /// Whether the phone is verified (always true after auth).
    pub phone_verified: bool,
    /// The user's coarse role.
    #[schema(example = "buyer")]
    pub role: String,
}

/// A successful verification: the access token plus the user.
#[derive(Debug, Serialize, ToSchema)]
pub struct VerifyOtpResponse {
    /// The signed access token (a JWT).
    pub access_token: String,
    /// The token scheme; always `"Bearer"`.
    #[schema(example = "Bearer")]
    pub token_type: String,
    /// Seconds until the access token expires.
    #[schema(example = 900)]
    pub expires_in_secs: i64,
    /// The refresh token — store securely; exchange it at `/v1/auth/refresh`.
    pub refresh_token: String,
    /// Seconds until the refresh token's idle expiry.
    #[schema(example = 2592000)]
    pub refresh_expires_in_secs: i64,
    /// The authenticated user.
    pub user: UserDto,
    /// True if this call registered a new user.
    pub is_new: bool,
}

impl From<RequestOtpRequest> for RequestOtpCommand {
    fn from(req: RequestOtpRequest) -> Self {
        RequestOtpCommand { phone: req.phone }
    }
}

impl From<RequestOtpResult> for RequestOtpResponse {
    fn from(result: RequestOtpResult) -> Self {
        RequestOtpResponse {
            challenge_id: result.challenge_id.to_string(),
            expires_in_secs: result.expires_in_secs,
        }
    }
}

impl TryFrom<VerifyOtpRequest> for VerifyOtpCommand {
    type Error = ApiError;
    fn try_from(req: VerifyOtpRequest) -> Result<Self, ApiError> {
        let challenge_id: OtpChallengeId = req
            .challenge_id
            .parse()
            .map_err(|_| ApiError::auth_validation("challenge_id must be a UUID"))?;
        Ok(VerifyOtpCommand {
            phone: req.phone,
            code: req.code,
            challenge_id,
        })
    }
}

impl From<VerifyOtpResult> for VerifyOtpResponse {
    fn from(result: VerifyOtpResult) -> Self {
        VerifyOtpResponse {
            access_token: result.access_token.token,
            token_type: "Bearer".to_string(),
            expires_in_secs: result.expires_in_secs,
            refresh_token: result.refresh_token.expose().to_string(),
            refresh_expires_in_secs: result.refresh_expires_in_secs,
            user: UserDto {
                id: result.user.id.to_string(),
                phone: result.user.phone.into_string(),
                phone_verified: result.user.phone_verified,
                role: result.user.role.as_str().to_string(),
            },
            is_new: result.is_new,
        }
    }
}

/// Exchange a refresh token for a fresh access + refresh pair.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct RefreshRequest {
    /// The opaque refresh token previously issued to this client.
    #[schema(example = "9f8e7d6c5b4a39281706f5e4d3c2b1a09f8e7d6c5b4a39281706f5e4d3c2b1a0")]
    #[validate(length(min = 16, max = 512))]
    pub refresh_token: String,
}

/// A freshly issued access + refresh token pair.
#[derive(Debug, Serialize, ToSchema)]
pub struct TokenPairResponse {
    /// The signed access token (a JWT).
    pub access_token: String,
    /// The token scheme; always `"Bearer"`.
    #[schema(example = "Bearer")]
    pub token_type: String,
    /// Seconds until the access token expires.
    #[schema(example = 900)]
    pub expires_in_secs: i64,
    /// The rotated refresh token — it replaces the one just presented.
    pub refresh_token: String,
    /// Seconds until the rotated refresh token's idle expiry.
    #[schema(example = 2592000)]
    pub refresh_expires_in_secs: i64,
}

/// End a session (or all sessions), identified by a refresh token.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct LogoutRequest {
    /// The refresh token identifying the session to end.
    #[schema(example = "9f8e7d6c5b4a39281706f5e4d3c2b1a09f8e7d6c5b4a39281706f5e4d3c2b1a0")]
    #[validate(length(min = 16, max = 512))]
    pub refresh_token: String,
}

/// The result of a logout — always success (logout is idempotent).
#[derive(Debug, Serialize, ToSchema)]
pub struct LogoutResponse {
    /// Always `true`; a logout never reports whether the token was valid.
    #[schema(example = true)]
    pub success: bool,
}

impl From<RefreshRequest> for RefreshSessionCommand {
    fn from(req: RefreshRequest) -> Self {
        RefreshSessionCommand {
            refresh_token: req.refresh_token,
        }
    }
}

impl From<RefreshSessionResult> for TokenPairResponse {
    fn from(result: RefreshSessionResult) -> Self {
        TokenPairResponse {
            access_token: result.access_token.token,
            token_type: "Bearer".to_string(),
            expires_in_secs: result.access_expires_in_secs,
            refresh_token: result.refresh_token.expose().to_string(),
            refresh_expires_in_secs: result.refresh_expires_in_secs,
        }
    }
}

impl From<LogoutRequest> for LogoutCommand {
    fn from(req: LogoutRequest) -> Self {
        LogoutCommand {
            refresh_token: req.refresh_token,
        }
    }
}

/// The authenticated user, as read from the access token (no database lookup —
/// richer profile is a later phase).
#[derive(Debug, Serialize, ToSchema)]
pub struct MeResponse {
    /// The authenticated user's id.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    /// The user's coarse role.
    #[schema(example = "buyer")]
    pub role: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::ResponseError;

    #[test]
    fn verify_request_rejects_a_non_uuid_challenge_id() {
        let req = VerifyOtpRequest {
            phone: "+2348012345678".into(),
            code: "424242".into(),
            challenge_id: "not-a-uuid".into(),
        };
        let err = VerifyOtpCommand::try_from(req).unwrap_err();
        assert_eq!(
            err.status_code(),
            actix_web::http::StatusCode::UNPROCESSABLE_ENTITY
        );
    }
}

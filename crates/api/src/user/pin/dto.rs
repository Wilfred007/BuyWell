//! Request/response DTOs for the transaction-PIN endpoints. Money-free. A PIN
//! never appears in a response, and `Debug` on the request types is derived
//! only over a `String` field that the handler consumes immediately, so the
//! request structs redact it by hand.

use std::fmt;

use kudicall_app::identity::pin::{
    RequestPinResetResult, ResetPinCommand, SetPinCommand, VerifyPinCommand, VerifyPinResetCommand,
};
use kudicall_common::{OtpChallengeId, UserId};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use validator::Validate;

use crate::error::ApiError;

/// Choose a first transaction PIN.
#[derive(Deserialize, Validate, ToSchema)]
pub struct SetPinRequest {
    /// The new PIN: exactly six digits.
    #[schema(example = "483920")]
    #[validate(length(min = 1, max = 12))]
    pub pin: String,
}

impl fmt::Debug for SetPinRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SetPinRequest { pin: [REDACTED] }")
    }
}

impl SetPinRequest {
    /// Build the use-case command for the authenticated user.
    pub fn into_command(self, user_id: UserId) -> SetPinCommand {
        SetPinCommand {
            user_id,
            pin: self.pin,
        }
    }
}

/// Check a transaction PIN.
#[derive(Deserialize, Validate, ToSchema)]
pub struct VerifyPinRequest {
    /// The PIN to check: four to six digits (older accounts may have a shorter one).
    #[schema(example = "483920")]
    #[validate(length(min = 1, max = 12))]
    pub pin: String,
}

impl fmt::Debug for VerifyPinRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("VerifyPinRequest { pin: [REDACTED] }")
    }
}

impl VerifyPinRequest {
    /// Build the use-case command for the authenticated user.
    pub fn into_command(self, user_id: UserId) -> VerifyPinCommand {
        VerifyPinCommand {
            user_id,
            pin: self.pin,
        }
    }
}

/// The code was sent; answer this challenge to authorise a PIN change.
#[derive(Debug, Serialize, ToSchema)]
pub struct RequestPinResetResponse {
    /// Identifier to send back to `/v1/user/pin/reset/verify`.
    #[schema(example = "3f2504e0-4f89-41d3-9a0c-0305e82c3301")]
    pub challenge_id: String,
    /// Seconds until the code expires.
    #[schema(example = 300)]
    pub expires_in_secs: i64,
}

impl From<RequestPinResetResult> for RequestPinResetResponse {
    fn from(result: RequestPinResetResult) -> Self {
        Self {
            challenge_id: result.challenge_id.to_string(),
            expires_in_secs: result.expires_in_secs,
        }
    }
}

/// Answer the PIN-reset code sent to the user's own phone.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct VerifyPinResetRequest {
    /// The `challenge_id` returned by `/v1/user/pin/reset/request`.
    #[schema(example = "3f2504e0-4f89-41d3-9a0c-0305e82c3301")]
    pub challenge_id: String,
    /// The six-digit code the user received by SMS.
    #[schema(example = "424242")]
    #[validate(length(equal = 6))]
    pub code: String,
}

impl VerifyPinResetRequest {
    /// Build the use-case command for the authenticated user.
    ///
    /// # Errors
    /// [`ApiError`] (422) if `challenge_id` is not a UUID.
    pub fn try_into_command(self, user_id: UserId) -> Result<VerifyPinResetCommand, ApiError> {
        let challenge_id: OtpChallengeId = self
            .challenge_id
            .parse()
            .map_err(|_| ApiError::auth_validation("challenge_id must be a UUID"))?;
        Ok(VerifyPinResetCommand {
            user_id,
            challenge_id,
            code: self.code,
        })
    }
}

/// Choose a new PIN after a verified reset code.
#[derive(Deserialize, Validate, ToSchema)]
pub struct ResetPinRequest {
    /// The new PIN: exactly six digits.
    #[schema(example = "719305")]
    #[validate(length(min = 1, max = 12))]
    pub pin: String,
}

impl fmt::Debug for ResetPinRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ResetPinRequest { pin: [REDACTED] }")
    }
}

impl ResetPinRequest {
    /// Build the use-case command for the authenticated user.
    pub fn into_command(self, user_id: UserId) -> ResetPinCommand {
        ResetPinCommand {
            user_id,
            pin: self.pin,
        }
    }
}

/// A PIN operation that succeeded. Carries no PIN data.
#[derive(Debug, Serialize, ToSchema)]
pub struct PinOkResponse {
    /// Always `true`; failures are returned as errors.
    #[schema(example = true)]
    pub success: bool,
}

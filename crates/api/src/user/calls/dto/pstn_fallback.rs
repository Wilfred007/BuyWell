//! Registered-callee PSTN fallback request and receipt.
use kudicall_common::UserId;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use validator::Validate;

/// A registered recipient already ringing on this channel.
#[derive(Debug, Deserialize, Validate, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct PstnFallbackRequest {
    /// Account to call using its verified phone number.
    #[schema(value_type = String, format = "uuid", example = "550e8400-e29b-41d4-a716-446655440000")]
    pub callee_user_id: UserId,
}

/// Result of the fallback attempt; duplicates do not cause another dial.
#[derive(Debug, Serialize, ToSchema)]
pub struct PstnFallbackResponse {
    /// True when SIP dial-out was requested; false for a duplicate.
    #[schema(example = true)]
    pub dispatched: bool,
}

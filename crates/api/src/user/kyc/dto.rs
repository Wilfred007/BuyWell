//! DTOs for the KYC endpoints (`/v1/kyc/*`).

use kudicall_app::kyc::{KycStatusResult, VerifyBvnResult};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use validator::{Validate, ValidationError};

/// A request to verify a bank verification number.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct VerifyBvnRequest {
    /// Eleven-digit BVN. Never logged.
    #[validate(custom(function = "validate_bvn_shape"))]
    #[schema(example = "12345678901")]
    pub bvn: String,
}

/// Eleven ASCII decimal digits, nothing else. The provider call itself is
/// the real check; this only rejects an obviously malformed value before
/// it reaches the use case.
fn validate_bvn_shape(bvn: &str) -> Result<(), ValidationError> {
    if bvn.len() == 11 && bvn.chars().all(|c| c.is_ascii_digit()) {
        Ok(())
    } else {
        Err(ValidationError::new("bvn_shape"))
    }
}

/// The outcome of a BVN verification attempt.
#[derive(Debug, Serialize, ToSchema)]
pub struct VerifyBvnResponse {
    /// Always true for a successful response.
    pub verified: bool,
    /// Whether an existing verified record avoided another provider call.
    pub already_verified: bool,
}

impl From<VerifyBvnResult> for VerifyBvnResponse {
    fn from(result: VerifyBvnResult) -> Self {
        Self {
            verified: result.verified,
            already_verified: result.already_verified,
        }
    }
}

/// The caller's current KYC state.
#[derive(Debug, Serialize, ToSchema)]
pub struct KycStatusResponse {
    /// Whether the caller has a confirmed, verified BVN on file.
    pub verified: bool,
}

impl From<KycStatusResult> for KycStatusResponse {
    fn from(result: KycStatusResult) -> Self {
        Self {
            verified: result.verified,
        }
    }
}

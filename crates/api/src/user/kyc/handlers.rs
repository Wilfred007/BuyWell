//! KYC handlers: `/v1/kyc/*`.

use std::sync::Arc;

use actix_web::web;

use kudicall_app::kyc::{CheckKycStatus, VerifyBvn, VerifyBvnCommand};

use crate::error::ApiError;
use crate::extractor::auth::AuthenticatedUser;
use crate::extractor::ValidatedJson;
use crate::openapi::tags;
use crate::user::kyc::dto::{KycStatusResponse, VerifyBvnRequest, VerifyBvnResponse};

/// Verify the caller's bank verification number (BVN).
///
/// Idempotent in effect: a caller who already has a verified BVN gets the
/// same success response without a second provider call.
#[utoipa::path(
    post,
    path = "/v1/kyc/bvn/verify",
    tag = tags::KYC,
    request_body = VerifyBvnRequest,
    responses(
        (status = 200, description = "BVN verified", body = VerifyBvnResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 422, description = "Malformed BVN, or the provider could not verify it", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn verify_bvn_handler(
    actor: AuthenticatedUser,
    body: ValidatedJson<VerifyBvnRequest>,
    uc: web::Data<Arc<VerifyBvn>>,
) -> Result<web::Json<VerifyBvnResponse>, ApiError> {
    let result = uc
        .execute(VerifyBvnCommand {
            user_id: actor.user_id,
            bvn: body.into_inner().bvn,
        })
        .await?;
    Ok(web::Json(result.into()))
}

/// Read the caller's current KYC verification status.
#[utoipa::path(
    get,
    path = "/v1/kyc/status",
    tag = tags::KYC,
    responses(
        (status = 200, description = "The caller's KYC state", body = KycStatusResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn check_kyc_status_handler(
    actor: AuthenticatedUser,
    uc: web::Data<Arc<CheckKycStatus>>,
) -> Result<web::Json<KycStatusResponse>, ApiError> {
    let result = uc.execute(actor.user_id).await?;
    Ok(web::Json(result.into()))
}

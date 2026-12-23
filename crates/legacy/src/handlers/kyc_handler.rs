use crate::{
    config::Config, errors::AppError, middleware::auth::AuthenticatedUser,
    models::store::kyc::BvnVerificationRequest, services::KycService,
};
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use log::info;
use sqlx::{Pool, Postgres};

pub async fn verify_bvn(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<BvnVerificationRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    info!("BVN verification request received for user_id: {}", user_id);

    let kyc_service = KycService::new(pool.get_ref().clone(), config.get_ref().clone());

    let result = kyc_service.verify_bvn(user_id, payload.bvn.clone()).await?;

    Ok(HttpResponse::Ok().json(result))
}

pub async fn check_kyc_status(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    let kyc_service = KycService::new(pool.get_ref().clone(), config.get_ref().clone());

    let is_verified = kyc_service.check_kyc_verification(user_id, "BVN").await?;

    Ok(HttpResponse::Ok().json(serde_json::json!({
        "status": "success",
        "verified": is_verified,
        "message": if is_verified { "KYC verification complete" } else { "KYC verification required" }
    })))
}

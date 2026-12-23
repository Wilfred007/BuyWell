use crate::{
    config::Config,
    errors::AppError,
    models::auth::user::CompleteSignupRequest,
    models::auth::{
        AdminAuthResponse, AdminLoginRequest, AdminVerifyOtpRequest, UserAuthResponse,
        UserRegistrationRequest, UserVerifyOtpRequest,
    },
    models::response::ApiResponse,
    services::AuthService,
    services::JwtService,
};
use actix_web::{web, HttpRequest, HttpResponse};
use sqlx::{Pool, Postgres};
use uuid::Uuid;

pub async fn user_request_otp(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    request: web::Json<UserRegistrationRequest>,
) -> Result<HttpResponse, AppError> {
    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());

    let response = auth_service
        .initiate_user_auth(request.phone_number.clone())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(response, "OTP sent successfully")))
}

pub async fn user_verify_otp(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    request: web::Json<UserVerifyOtpRequest>,
) -> Result<HttpResponse, AppError> {
    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());

    // Normalize phone number to ensure + prefix
    let normalized_phone = if request.phone_number.starts_with("+") {
        request.phone_number.clone()
    } else {
        format!("+{}", request.phone_number)
    };

    let (user, token, exists) = auth_service
        .verify_user_otp(
            normalized_phone,
            request.otp_code.clone(),
            request.pin_id.clone(),
        )
        .await?;

    let response = UserAuthResponse {
        user,
        token,
        exists,
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "User authenticated successfully",
    )))
}

pub async fn admin_login(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    request: web::Json<AdminLoginRequest>,
) -> Result<HttpResponse, AppError> {
    log::info!("Admin login attempt for email: {}", request.email);
 // Never log the request payload — it carries the password.
    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());

    let response = auth_service
        .initiate_admin_auth(request.email.clone(), request.password.clone())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(response, "OTP sent successfully")))
}

pub async fn admin_verify_otp(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    request: web::Json<AdminVerifyOtpRequest>,
) -> Result<HttpResponse, AppError> {
    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());

    let (admin, token) = auth_service
        .verify_admin_otp(
            request.email.clone(),
            request.otp_code.clone(),
            request.pin_id.clone(),
        )
        .await?;

    let response = AdminAuthResponse { admin, token };

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Admin authenticated successfully",
    )))
}

pub async fn user_complete_signup(
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    request: web::Json<CompleteSignupRequest>,
    user_id: web::ReqData<uuid::Uuid>,
) -> Result<HttpResponse, AppError> {
    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());

    let user_dto = auth_service
        .complete_user_signup(user_id.into_inner(), request.into_inner())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        user_dto,
        "User profile completed successfully",
    )))
}

pub async fn logout(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let auth_header = req.headers().get("Authorization");
    let token = match auth_header {
        Some(header) => {
            let header_str = header.to_str().map_err(|_| {
                AppError::AuthenticationError("Invalid Authorization header".to_string())
            })?;

            if !header_str.starts_with("Bearer ") {
                return Err(AppError::AuthenticationError(
                    "Invalid token format".to_string(),
                ));
            }

            &header_str[7..]
        }
        None => {
            return Err(AppError::AuthenticationError(
                "No token provided".to_string(),
            ))
        }
    };

    // Decode JWT to extract user_id before invalidating (so we can clean up device tokens)
    let jwt_service = JwtService::new(
        config.auth.jwt_secret.clone(),
        config.auth.session_duration_hours,
    );
    let user_id: Option<Uuid> = jwt_service
        .validate_token(token)
        .ok()
        .and_then(|data| Uuid::parse_str(&data.claims.sub).ok());

    let auth_service = AuthService::new(pool.get_ref().clone(), config.get_ref().clone());

    auth_service.invalidate_token(token).await?;

    // Delete the user's device row so stale VoIP/FCM tokens are not used after logout.
    // If the user logs back in on the same or a new device, the app will re-register
    // the current token via POST /user/voip-token or POST /user/device-token.
    if let Some(uid) = user_id {
        if let Err(e) = sqlx::query("DELETE FROM user_devices WHERE user_id = $1")
            .bind(uid)
            .execute(pool.get_ref())
            .await
        {
            // Non-fatal: log and continue — the token blacklist already prevents re-use.
            log::warn!("Failed to delete user_devices row on logout for user {}: {}", uid, e);
        } else {
            log::info!("Cleared device tokens on logout for user {}", uid);
        }

        // Also clear the legacy users.device_token column. Call notification lookup
        // falls back to this column when user_devices has no rows for the user, so
        // leaving it set here re-arms delivery to whoever now holds the physical
        // device — ringing the wrong account after an account switch on shared hardware.
        if let Err(e) = sqlx::query(
            "UPDATE users SET device_token = NULL, updated_at = NOW() WHERE id = $1",
        )
        .bind(uid)
        .execute(pool.get_ref())
        .await
        {
            log::warn!(
                "Failed to clear legacy users.device_token on logout for user {}: {}",
                uid,
                e
            );
        }
    }

    Ok(HttpResponse::Ok().json(ApiResponse::success((), "Logged out successfully")))
}

use crate::{
    config::Config, errors::AppError, models::response::ApiResponse, services::JwtService,
    utils::jwt::extract_token_from_header,
};
use actix_web::{web, HttpRequest, HttpResponse};
use chrono::{DateTime, TimeZone, Utc};
use serde::Serialize;
use uuid::Uuid;

#[derive(Serialize)]
pub struct TokenInfoResponse {
    pub valid: bool,
    pub subject: Option<Uuid>,
    pub role: Option<String>,
    pub issued_at: Option<DateTime<Utc>>,
    pub expires_at: Option<DateTime<Utc>>,
    pub is_expired: bool,
    pub details: Option<String>,
}

pub async fn token_info(
    req: HttpRequest,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    // Create token info response with default values
    let mut response = TokenInfoResponse {
        valid: false,
        subject: None,
        role: None,
        issued_at: None,
        expires_at: None,
        is_expired: true,
        details: None,
    };

    // Extract token from header
    let token = match extract_token_from_header(&req) {
        Ok(token) => token,
        Err(e) => {
            response.details = Some(e.to_string());
            return Ok(HttpResponse::Ok().json(ApiResponse::success(
                response,
                "Token information retrieved",
            )));
        }
    };

    // Initialize JWT service
    let jwt_service = JwtService::new(
        config.auth.jwt_secret.clone(),
        config.auth.session_duration_hours,
    );

    // Validate token
    match jwt_service.validate_token(&token) {
        Ok(token_data) => {
            let claims = token_data.claims;
            let now = Utc::now().timestamp();

            // Extract information
            if let Ok(sub_id) = Uuid::parse_str(&claims.sub) {
                response.subject = Some(sub_id);
            }
            response.valid = true;
            response.role = Some(claims.role);
            response.issued_at = Some(Utc.timestamp_opt(claims.iat, 0).unwrap());
            response.expires_at = Some(Utc.timestamp_opt(claims.exp, 0).unwrap());
            response.is_expired = claims.exp < now;
            response.details = Some("Token is valid".to_string());
        }
        Err(e) => {
            response.details = Some(e.to_string());
        }
    }

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Token information retrieved",
    )))
}

pub async fn refresh_token(
    req: HttpRequest,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    // Extract token from header
    let token = extract_token_from_header(&req)?;

    // Initialize JWT service
    let jwt_service = JwtService::new(
        config.auth.jwt_secret.clone(),
        config.auth.session_duration_hours,
    );

    // Validate token
    let token_data = jwt_service.validate_token(&token)?;
    let claims = token_data.claims;

    // Check if token is already expired
    let now = Utc::now().timestamp();
    if claims.exp < now {
        return Err(AppError::AuthenticationError(
            "Token has expired".to_string(),
        ));
    }

    // Generate new token based on role
    let new_token = match claims.role.as_str() {
        "user" => {
            if let Ok(user_id) = Uuid::parse_str(&claims.sub) {
                jwt_service.generate_user_token(user_id)?
            } else {
                return Err(AppError::AuthenticationError(
                    "Invalid user ID in token".to_string(),
                ));
            }
        }
        "admin" => {
            if let Ok(admin_id) = Uuid::parse_str(&claims.sub) {
                jwt_service.generate_admin_token(admin_id)?
            } else {
                return Err(AppError::AuthenticationError(
                    "Invalid admin ID in token".to_string(),
                ));
            }
        }
        _ => {
            return Err(AppError::AuthenticationError(
                "Invalid role in token".to_string(),
            ));
        }
    };

    #[derive(Serialize)]
    struct RefreshResponse {
        token: String,
        expires_at: DateTime<Utc>,
    }

    // Calculate new expiration
    let expires_at =
        Utc::now() + chrono::Duration::hours(config.auth.session_duration_hours as i64);
    let response = RefreshResponse {
        token: new_token,
        expires_at,
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        response,
        "Token refreshed successfully",
    )))
}

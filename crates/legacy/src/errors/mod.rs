use crate::models::response::ApiResponse;
use actix_web::{http::StatusCode, HttpResponse, ResponseError};
use serde::{Deserialize, Serialize};
use serde_json::json;
use thiserror::Error;
use validator::ValidationErrors;

#[derive(Debug, Error, Deserialize, Serialize)]
pub enum AppError {
    #[error("Authentication error: {0}")]
    AuthenticationError(String),

    #[error("Authorization error: {0}")]
    AuthorizationError(String),

    #[error("Validation error: {0}")]
    ValidationError(String),

    #[error("Database error: {0}")]
    DatabaseError(String),

    #[error("Redis error: {0}")]
    RedisError(String),

    #[error("Not found: {0}")]
    NotFoundError(String),

    #[error("Conflict: {0}")]
    ConflictError(String),

    #[error("Internal server error: {0}")]
    InternalServerError(String),

    #[error("Bad request: {0}")]
    BadRequestError(String),

    #[error("{0}")]
    SerializationError(String),

    #[error("External service error: {0}")]
    ExternalServiceError(String),

    #[error("OTP error: {0}")]
    OtpError(String),

    #[error("Rate limit exceeded: {0}")]
    RateLimitExceededError(String),

    #[error("Configuration error: {0}")]
    ConfigurationError(String),

    #[error("Parse error: {0}")]
    ParseError(String),

    #[error("Processing error: {0}")]
    ProcessingError(String),

    #[error("Forbidden: {0}")]
    ForbiddenError(String),

    // Chat-specific errors
    #[error("Conversation not found: {0}")]
    ConversationNotFound(String),

    #[error("Message encryption error: {0}")]
    MessageEncryptionError(String),

    #[error("Invalid conversation participant: {0}")]
    InvalidConversationParticipant(String),
}

#[derive(Serialize, Deserialize)]
pub struct ErrorResponse {
    pub status: String,
    pub message: String,
}

impl ResponseError for AppError {
    fn error_response(&self) -> HttpResponse {
        // Handle RateLimitExceededError specifically
        if let AppError::RateLimitExceededError(error_message) = self {
            return HttpResponse::TooManyRequests().json(json!({
                "error": "rate_limit_exceeded",
                "message": error_message
            }));
        }

        // Default handling for all other errors
        let status = self.status_code();
        let api_response = ApiResponse::<()>::error(&self.to_string());
        HttpResponse::build(status).json(api_response)
    }

    fn status_code(&self) -> StatusCode {
        match self {
            AppError::AuthenticationError(_) => StatusCode::UNAUTHORIZED,
            AppError::AuthorizationError(_) => StatusCode::FORBIDDEN,
            AppError::ValidationError(_) => StatusCode::BAD_REQUEST,
            AppError::DatabaseError(_) => StatusCode::INTERNAL_SERVER_ERROR,
            AppError::RedisError(_) => StatusCode::INTERNAL_SERVER_ERROR,
            AppError::NotFoundError(_) => StatusCode::NOT_FOUND,
            AppError::ConflictError(_) => StatusCode::CONFLICT,
            AppError::InternalServerError(_) => StatusCode::INTERNAL_SERVER_ERROR,
            AppError::BadRequestError(_) => StatusCode::BAD_REQUEST,
            AppError::SerializationError(_) => StatusCode::INTERNAL_SERVER_ERROR,
            AppError::ExternalServiceError(_) => StatusCode::SERVICE_UNAVAILABLE,
            AppError::OtpError(_) => StatusCode::BAD_REQUEST,
            AppError::RateLimitExceededError(_) => StatusCode::TOO_MANY_REQUESTS,
            AppError::ConfigurationError(_) => StatusCode::INTERNAL_SERVER_ERROR,
            AppError::ParseError(_) => StatusCode::BAD_REQUEST,
            AppError::ProcessingError(_) => StatusCode::INTERNAL_SERVER_ERROR,
            AppError::ForbiddenError(_) => StatusCode::FORBIDDEN,
            AppError::ConversationNotFound(_) => StatusCode::NOT_FOUND,
            AppError::MessageEncryptionError(_) => StatusCode::INTERNAL_SERVER_ERROR,
            AppError::InvalidConversationParticipant(_) => StatusCode::FORBIDDEN,
        }
    }
}

impl From<sqlx::Error> for AppError {
    fn from(err: sqlx::Error) -> Self {
        match err {
            sqlx::Error::RowNotFound => AppError::NotFoundError("Record not found".to_string()),
            sqlx::Error::Database(db_err) => {
                let message = db_err.message().to_string();
                // Check database error codes for Postgres
                if let Some(code) = db_err.code() {
                    match code.as_ref() {
                        // Unique violation
                        "23505" => AppError::ConflictError(format!("Duplicate entry: {}", message)),
                        // Foreign key violation
                        "23503" => {
                            AppError::ValidationError(format!("Foreign key violation: {}", message))
                        }
                        _ => AppError::DatabaseError(format!("Database error: {}", message)),
                    }
                } else {
                    AppError::DatabaseError(format!("Database error: {}", message))
                }
            }
            _ => AppError::DatabaseError(format!("Database error: {}", err)),
        }
    }
}

impl From<serde_json::Error> for AppError {
    fn from(err: serde_json::Error) -> Self {
        AppError::SerializationError(format!("JSON serialization error: {}", err))
    }
}

impl From<redis::RedisError> for AppError {
    fn from(err: redis::RedisError) -> Self {
        AppError::RedisError(format!("Redis error: {}", err))
    }
}

impl From<argon2::password_hash::Error> for AppError {
    fn from(err: argon2::password_hash::Error) -> Self {
        AppError::InternalServerError(format!("Password hashing error: {}", err))
    }
}

impl From<reqwest::Error> for AppError {
    fn from(err: reqwest::Error) -> Self {
        AppError::ExternalServiceError(format!("HTTP request error: {}", err))
    }
}

impl From<ValidationErrors> for AppError {
    fn from(err: ValidationErrors) -> Self {
        AppError::ValidationError(format!("Validation error: {}", err))
    }
}

#[cfg(feature = "clip")]
impl From<candle_core::Error> for AppError {
    fn from(err: candle_core::Error) -> Self {
        AppError::ProcessingError(format!("Candle core error: {}", err))
    }
}

impl From<actix_multipart::MultipartError> for AppError {
    fn from(err: actix_multipart::MultipartError) -> Self {
        AppError::ValidationError(format!("Multipart form error: {}", err))
    }
}

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

// Admin model for database operations
#[derive(Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct Admin {
    pub id: Uuid,
    pub email: String,
    pub phone_number: String,
    pub password_hash: String,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

// Admin login request DTO
#[derive(Debug, Deserialize)]
pub struct AdminLoginRequest {
    pub email: String,
    pub password: String,
}

// Admin OTP verification request DTO
#[derive(Debug, Deserialize)]
pub struct AdminVerifyOtpRequest {
    pub email: String,
    pub otp_code: String,
    pub pin_id: Option<String>,
}

// Admin authentication response DTO
#[derive(Debug, Serialize)]
pub struct AdminAuthResponse {
    pub token: String,
    pub admin: AdminDto,
}

// Admin DTO for responses
#[derive(Debug, Serialize, Deserialize)]
pub struct AdminDto {
    pub id: Uuid,
    pub email: String,
    pub phone_number: String,
    pub status: String,
    pub created_at: DateTime<Utc>,
}

// Implementation with conversion methods
impl From<Admin> for AdminDto {
    fn from(admin: Admin) -> Self {
        AdminDto {
            id: admin.id,
            email: admin.email,
            phone_number: admin.phone_number,
            status: admin.status,
            created_at: admin.created_at,
        }
    }
}

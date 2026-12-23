use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

// OTP model for database operations
#[derive(Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct Otp {
    pub id: Uuid,
    pub user_id: Option<Uuid>,
    pub admin_id: Option<Uuid>,
    pub phone_number: String,
    pub otp_code: String,
    pub otp_type: String,
    pub expires_at: DateTime<Utc>,
    pub verified: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

// OTP creation request DTO
#[derive(Debug, Deserialize)]
pub struct CreateOtpRequest {
    pub phone_number: String,
    pub otp_type: String,
}

// OTP verification request DTO
#[derive(Debug, Deserialize)]
pub struct VerifyOtpRequest {
    pub phone_number: String,
    pub otp_code: String,
    pub otp_type: String,
}

// OTP response DTO
#[derive(Debug, Serialize)]
pub struct OtpResponse {
    pub message: String,
    pub expires_at: DateTime<Utc>,
    pub pin_id: Option<String>,
}

// SMS request for Termii API (standard SMS)
#[derive(Debug, Serialize)]
pub struct TermiiSmsRequest {
    pub api_key: String,
    pub to: String,
    pub from: String,
    pub sms: String,
    pub channel: String,
}

// Termii OTP request (for in/pin API)
#[derive(Debug, Serialize)]
pub struct TermiiInAppRequest {
    pub api_key: String,
    pub message_type: String,
    pub to: String,
    pub from: String,
    pub channel: String,
    pub pin_attempts: u32,
    pub pin_time_to_live: u32,
    pub pin_length: u32,
    pub pin_placeholder: String,
    pub message_text: String,
    pub pin_type: String,
}

// Termii OTP verification request
#[derive(Debug, Serialize)]
pub struct TermiiVerifyRequest {
    pub api_key: String,
    pub pin_id: String,
    pub pin: String,
}

// SMS response from Termii API
#[derive(Debug, Deserialize)]
pub struct TermiiSmsResponse {
    #[allow(dead_code)]
    pub message_id: Option<String>,
    pub message: String,
    pub balance: Option<f64>,
    pub user: Option<String>,
    pub code: Option<String>,
}

// OTP send response from Termii API
#[derive(Debug, Deserialize)]
pub struct TermiiInAppResponse {
    #[serde(rename = "pinId")]
    pub pin_id: Option<String>,
    pub to: Option<String>,
    pub status: Option<String>,
    pub message: Option<String>,
    #[serde(rename = "smsStatus")]
    pub sms_status: Option<String>,
}

// OTP verification response from Termii API
#[derive(Debug, Deserialize)]
pub struct TermiiVerifyResponse {
    #[serde(rename = "pinId")]
    pub pin_id: Option<String>,
    pub verified: Option<serde_json::Value>, // Allow either String or Boolean
    pub msisdn: Option<String>,
}

// Email Token request for Termii API
#[derive(Debug, Serialize)]
pub struct TermiiEmailRequest {
    pub api_key: String,
    pub email_address: String,
    pub code: String,
    pub email_configuration_id: String,
}

// Email Token response from Termii API
#[derive(Debug, Deserialize)]
pub struct TermiiEmailResponse {
    pub code: Option<String>,
    pub message_id: Option<String>,
    pub message: String,
    pub balance: Option<serde_json::Value>, // Changed to Value to accept string or number
    pub user: Option<String>,
}

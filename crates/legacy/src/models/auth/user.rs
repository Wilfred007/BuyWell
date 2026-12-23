use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use uuid::Uuid;

// Role enum for user roles
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::Type, PartialEq, Eq)]
#[sqlx(type_name = "user_role")]
pub enum UserRole {
    Buyer,
    Seller,
}

#[derive(Debug, Clone, Serialize, Deserialize, sqlx::Type, PartialEq, Eq)]
#[sqlx(type_name = "gender_type")]
pub enum Gender {
    Male,
    Female,
    Other,
    PreferNotToSay,
}
// User model for database operations
#[derive(Debug, Serialize, Deserialize, sqlx::FromRow, Clone)]
pub struct User {
    pub id: Uuid,
    pub phone_number: String,
    pub phone_verified: bool,
    pub email: Option<String>,
    pub email_verified: bool,
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    pub gender: Option<Gender>,
    pub date_of_birth: Option<chrono::NaiveDate>,
    // pub username: Option<String>,
    pub role: UserRole,
    pub profile_image_id: Option<String>, // Added field for Cloudflare Images ID
    pub country: Option<String>,
    pub state: Option<String>,
    pub city: Option<String>,
    pub website: Option<String>,
    pub transaction_pin_hash: Option<String>, // Made Option<String> as it's set post-OTP
    pub device_token: Option<String>,
    pub device_info: Option<JsonValue>, // Use JsonValue for JSONB
    pub settings: Option<JsonValue>,    // Use JsonValue for JSONB
    pub kyc_identifier_hash: Option<String>,
    pub loyalty_points: i64,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

// DTO for completing signup - fields provided by user after OTP
#[derive(Debug, Deserialize)]
pub struct CompleteSignupRequest {
    pub first_name: String,
    pub last_name: String,
    // pub username: Option<String>,
    pub transaction_pin: String,
    pub gender: Option<Gender>,
    pub country: Option<String>,
    pub state: Option<String>,
    pub city: Option<String>,
    pub profile_image_id: Option<String>,
}

// Response type for signup with profile image
#[derive(Debug, Serialize)]
pub struct SignupWithImageResponse {
    pub user: UserDto,
    pub image: Option<ProfileImageDetails>,
}

#[derive(Debug, Serialize)]
pub struct ProfileImageDetails {
    pub id: String,
    pub url: String,
    pub filename: String,
}

// User registration request DTO
#[derive(Debug, Deserialize)]
pub struct UserRegistrationRequest {
    pub phone_number: String,
}

// User OTP verification request DTO
#[derive(Debug, Deserialize)]
pub struct UserVerifyOtpRequest {
    pub phone_number: String,
    pub otp_code: String,
    pub pin_id: Option<String>,
}

// User authentication response DTO
#[derive(Debug, Serialize)]
pub struct UserAuthResponse {
    pub token: String,
    pub user: UserDto,
    pub exists: bool, // Indicates whether the user was already registered on the platform
}

#[derive(Debug, Deserialize)]
pub struct ResetPinRequest {
    pub pin: String,
}

#[derive(Debug, Deserialize)]
pub struct VerifyPinResetRequest {
    pub pin_id: String,
    pub code: String,
}

#[derive(Debug, Serialize)]
pub struct VerifyPinResetResponse {
    pub verified: bool,
    pub message: String,
    pub user: UserDto,
    pub token: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct VerifyPinRequest {
    pub pin: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct VerifyPinResponse {
    pub is_valid: bool,
}

// Account recovery request DTOs
#[derive(Debug, Deserialize)]
pub struct InitiateAccountRecoveryRequest {
    pub email: String,
}

#[derive(Debug, Deserialize)]
pub struct VerifyRecoveryEmailOtpRequest {
    pub email: String,
    pub otp_code: String,
}

#[derive(Debug, Deserialize)]
pub struct UpdatePhoneNumberRequest {
    pub recovery_session_id: String,
    pub new_phone_number: String,
}

#[derive(Debug, Deserialize)]
pub struct VerifyNewPhoneOtpRequest {
    pub recovery_session_id: String,
    pub otp_code: String,
    pub pin_id: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CompleteAccountRecoveryRequest {
    pub recovery_session_id: String,
    pub new_transaction_pin: String,
}

// General Email Verification Models
#[derive(Debug, Serialize, Deserialize)]
pub struct SendEmailVerificationRequest {
    pub email: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct VerifyEmailRequest {
    pub email: String,
    pub otp_code: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct EmailVerificationResponse {
    pub message: String,
    pub email_verified: bool,
    pub user: Option<UserDto>,
}

// Account recovery response DTOs
#[derive(Debug, Serialize)]
pub struct AccountRecoveryResponse {
    pub message: String,
    pub recovery_session_id: Option<String>,
    pub pin_id: Option<String>,
}

// Complete account recovery response with user info and JWT
#[derive(Debug, Serialize)]
pub struct CompleteAccountRecoveryResponse {
    pub message: String,
    pub user: UserDto,
    pub token: String,
}

// Account recovery session model
#[derive(Debug, Serialize, Deserialize, sqlx::FromRow, Clone)]
pub struct AccountRecoverySession {
    pub id: Uuid,
    pub user_id: Uuid,
    pub email: String,
    pub email_otp_verified: bool,
    pub new_phone_number: Option<String>,
    pub phone_otp_verified: bool,
    pub pin_id: Option<String>,
    pub expires_at: DateTime<Utc>,
    pub completed: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}
// User DTO for responses - adjust fields as needed
#[derive(Debug, Serialize, Deserialize, Clone)] // Add Clone
pub struct UserDto {
    pub id: Uuid,
    pub phone_number: String,
    pub phone_verified: bool, // Include verification status
    pub email: Option<String>,
    pub email_verified: bool, // Include verification status
    pub first_name: Option<String>,
    pub last_name: Option<String>,
    // pub username: Option<String>,
    pub role: String,
    pub gender: Option<String>,
    pub date_of_birth: Option<String>,
    pub profile_image_id: Option<String>, // Added field for Cloudflare Images ID
    pub profile_image_url: Option<String>, // Added field for constructed Cloudflare URL
    pub country: Option<String>,
    pub state: Option<String>,
    pub city: Option<String>,
    pub website: Option<String>,
    pub created_at: DateTime<Utc>,
    pub has_pin_set: bool,          // Indicate if PIN is set
    pub is_kyc_verified: bool,      // Indicate if KYC verification is completed
    pub loyalty_points: i64,
    pub store_id: Option<Uuid>,     // Store ID if user has a store
    pub store_name: Option<String>, // Store name if user has a store
}

// Implementation with conversion methods
impl From<User> for UserDto {
    fn from(user: User) -> Self {
        // Construct Cloudflare image URL if image ID exists
        let profile_image_url = user.profile_image_id.as_ref().map(|id| {
            // Get the config from environment to construct the URL
            let config = crate::config::Config::from_env();
            format!("{}/{}/public", config.cloudflare.delivery_url, id)
        });

        let gender_str = user.gender.as_ref().map(|g| match g {
            Gender::Male => "Male".to_string(),
            Gender::Female => "Female".to_string(),
            Gender::Other => "Other".to_string(),
            Gender::PreferNotToSay => "PreferNotToSay".to_string(),
        });

        let dob_str = user
            .date_of_birth
            .map(|dob| dob.format("%Y-%m-%d").to_string());

        UserDto {
            id: user.id,
            phone_number: user.phone_number,
            phone_verified: user.phone_verified,
            email: user.email,
            email_verified: user.email_verified,
            first_name: user.first_name,
            last_name: user.last_name,
            // username: user.username,
            role: user.role.to_string(),
            gender: gender_str,
            date_of_birth: dob_str,
            profile_image_id: user.profile_image_id,
            profile_image_url,
            country: user.country,
            state: user.state,
            city: user.city,
            website: user.website,
            created_at: user.created_at,
            has_pin_set: user.transaction_pin_hash.is_some(), // Check if hash exists
            is_kyc_verified: user.kyc_identifier_hash.is_some(), // Check if KYC hash exists
            loyalty_points: user.loyalty_points,
            store_id: None,   // Default to None, use with_store_id method to populate
            store_name: None, // Default to None, use from_user_with_store method to populate
        }
    }
}

impl UserDto {
    /// Create a UserDto with store information
    pub fn with_store_id(mut self, store_id: Option<Uuid>) -> Self {
        self.store_id = store_id;
        self
    }

    /// Create a UserDto with store information including name
    pub fn with_store_info(mut self, store_id: Option<Uuid>, store_name: Option<String>) -> Self {
        self.store_id = store_id;
        self.store_name = store_name;
        self
    }

    /// Create a UserDto from User with store information
    pub async fn from_user_with_store(user: User, db: &sqlx::PgPool) -> Result<Self, sqlx::Error> {
        let mut user_dto = UserDto::from(user.clone());

        // Query for the user's active store (both id and name)
        let store_info = sqlx::query_as::<_, (Uuid, String)>(
            "SELECT id, name FROM stores WHERE owner_id = $1 AND status = 'active' LIMIT 1",
        )
        .bind(user.id)
        .fetch_optional(db)
        .await?;

        if let Some((store_id, store_name)) = store_info {
            user_dto.store_id = Some(store_id);
            user_dto.store_name = Some(store_name);
        }

        Ok(user_dto)
    }
}

// Implementation for UserRole
impl UserRole {
    pub fn to_string(&self) -> String {
        match self {
            UserRole::Buyer => "Buyer".to_string(),
            UserRole::Seller => "Seller".to_string(),
        }
    }
}

impl Gender {
    pub fn to_string(&self) -> String {
        match self {
            Gender::Male => "Male".to_string(),
            Gender::Female => "Female".to_string(),
            Gender::Other => "Other".to_string(),
            Gender::PreferNotToSay => "PreferNotToSay".to_string(),
        }
    }
}

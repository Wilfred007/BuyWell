use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// BVN verification request model
#[derive(Debug, Serialize, Deserialize)]
pub struct BvnVerificationRequest {
    pub bvn: String,
}

/// BVN verification response from the external API
#[derive(Debug, Serialize, Deserialize)]
pub struct BvnVerificationResponse {
    pub status: bool,
    pub message: String,
    pub data: Option<BvnData>,
}

/// BVN data from the verification response
#[derive(Debug, Serialize, Deserialize)]
pub struct BvnData {
    pub bvn: String,
    pub first_name: String,
    pub middle_name: Option<String>,
    pub last_name: String,
    pub dob: String,
    pub mobile: String,
    pub formatted_dob: String,
    pub is_blacklisted: String,
}

/// KYC verification status in the database
#[derive(Debug, Serialize, Deserialize, sqlx::Type, PartialEq, Eq, Copy, Clone)]
#[sqlx(type_name = "kyc_status")]
pub enum KycStatus {
    Pending,
    Verified,
    Failed,
}

/// KYC verification record in the database
#[derive(Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct KycVerification {
    pub id: Uuid,
    pub user_id: Uuid,
    pub identifier_type: String, // "BVN", "NIN", etc.
    pub identifier_hash: String, // Hashed value of the identifier
    pub status: KycStatus,
    pub verification_data: serde_json::Value, // Stored verification data
    pub verified_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Response for KYC verification
#[derive(Debug, Serialize)]
pub struct KycVerificationResponse {
    pub status: String,
    pub message: String,
    pub verified: bool,
}

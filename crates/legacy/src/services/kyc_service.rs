use crate::{
    config::Config,
    errors::AppError,
    models::{
        auth::User,
        store::kyc::{
            BvnVerificationResponse, KycStatus, KycVerification, KycVerificationResponse,
        },
    },
};
use argon2::{
    password_hash::{rand_core::OsRng, PasswordHasher, SaltString},
    Argon2,
};
use chrono::Utc;
use log::{error, info};
use reqwest::Client;
use sqlx::{Pool, Postgres};
use uuid::Uuid;

pub struct KycService {
    db: Pool<Postgres>,
    config: Config,
    http_client: Client,
}

impl KycService {
    pub fn new(db: Pool<Postgres>, config: Config) -> Self {
        Self {
            db,
            config,
            http_client: Client::new(),
        }
    }

    /// Verify BVN through an external service
    pub async fn verify_bvn(
        &self,
        user_id: Uuid,
        bvn: String,
    ) -> Result<KycVerificationResponse, AppError> {
        info!("Starting BVN verification for user_id: {}", user_id);

        // Basic validation for BVN
        if bvn.len() != 11 || !bvn.chars().all(char::is_numeric) {
            return Err(AppError::ValidationError(
                "BVN must be 11 numeric digits".to_string(),
            ));
        }

        // Check if user exists
        let user = self.get_user(user_id).await?;

        // Check if user already has verified KYC
        if let Some(_) = &user.kyc_identifier_hash {
            let is_verified = self.check_kyc_verification(user_id, "BVN").await?;
            if is_verified {
                return Ok(KycVerificationResponse {
                    status: "success".to_string(),
                    message: "BVN already verified".to_string(),
                    verified: true,
                });
            }
        }

        // Verify BVN using external service
        let verification_result = self.verify_bvn_external(&bvn).await?;

        if verification_result.status {
            // Generate hash for the BVN
            let bvn_hash = self.hash_identifier(&bvn)?;

            // Store verification in database
            let verification_data =
                serde_json::to_value(&verification_result.data).map_err(|e| {
                    AppError::SerializationError(format!(
                        "Failed to serialize verification data: {}",
                        e
                    ))
                })?;

            // Save KYC verification record
            let _ = self
                .save_kyc_verification(
                    user_id,
                    "BVN",
                    &bvn_hash,
                    KycStatus::Verified,
                    verification_data,
                )
                .await?;

            // Update user's kyc_identifier_hash
            self.update_user_kyc_hash(user_id, &bvn_hash).await?;

            Ok(KycVerificationResponse {
                status: "success".to_string(),
                message: "BVN verified successfully".to_string(),
                verified: true,
            })
        } else {
            // Store failed verification attempt
            let verification_data = serde_json::to_value(&verification_result).map_err(|e| {
                AppError::SerializationError(format!(
                    "Failed to serialize verification data: {}",
                    e
                ))
            })?;

            self.save_kyc_verification(
                user_id,
                "BVN",
                &"failed".to_string(),
                KycStatus::Failed,
                verification_data,
            )
            .await?;

            Err(AppError::ValidationError(format!(
                "BVN verification failed: {}",
                verification_result.message
            )))
        }
    }

    /// Check if a user has completed KYC verification for a specific type
    pub async fn check_kyc_verification(
        &self,
        user_id: Uuid,
        identifier_type: &str,
    ) -> Result<bool, AppError> {
        let kyc_verification = sqlx::query_as::<_, KycVerification>(
            "SELECT * FROM kyc_verifications WHERE user_id = $1 AND identifier_type = $2 AND status = 'Verified'",
        )
        .bind(user_id)
        .bind(identifier_type)
        .fetch_optional(&self.db)
        .await?;

        Ok(kyc_verification.is_some())
    }

    /// Verifies BVN using external API
    async fn verify_bvn_external(&self, bvn: &str) -> Result<BvnVerificationResponse, AppError> {
        let paystack_url = format!(
            "{}/bank/resolve_bvn/{}",
            self.config.kyc.paystack_base_url, bvn
        );

        info!("Making Paystack BVN verification request");

        let response = self
            .http_client
            .get(&paystack_url)
            .header(
                "Authorization",
                format!("Bearer {}", self.config.kyc.paystack_secret_key),
            )
            .header("Content-Type", "application/json")
            .send()
            .await
            .map_err(|e| {
                error!("BVN verification request failed: {}", e);
                AppError::ExternalServiceError(format!(
                    "Failed to communicate with Paystack BVN service: {}",
                    e
                ))
            })?;

        if !response.status().is_success() {
            let error_text = response.text().await.unwrap_or_default();
            error!("BVN verification API error: {}", error_text);
            return Err(AppError::ExternalServiceError(format!(
                "Paystack BVN verification API error: {}",
                error_text
            )));
        }

        let verification_response: BvnVerificationResponse =
            response.json().await.map_err(|e| {
                AppError::SerializationError(format!(
                    "Failed to parse Paystack BVN verification response: {}",
                    e
                ))
            })?;

        Ok(verification_response)
    }

    /// Hash identifiers securely
    fn hash_identifier(&self, identifier: &str) -> Result<String, AppError> {
        let salt = SaltString::generate(&mut OsRng);
        let argon2 = Argon2::default();
        let identifier_hash = argon2
            .hash_password(identifier.as_bytes(), &salt)
            .map_err(|e| {
                AppError::InternalServerError(format!("Failed to hash identifier: {}", e))
            })?
            .to_string();

        Ok(identifier_hash)
    }

    /// Save KYC verification to database
    async fn save_kyc_verification(
        &self,
        user_id: Uuid,
        identifier_type: &str,
        identifier_hash: &str,
        status: KycStatus,
        verification_data: serde_json::Value,
    ) -> Result<KycVerification, AppError> {
        // Check if verification already exists for this user and identifier type
        let existing = sqlx::query_as::<_, KycVerification>(
            "SELECT * FROM kyc_verifications WHERE user_id = $1 AND identifier_type = $2",
        )
        .bind(user_id)
        .bind(identifier_type)
        .fetch_optional(&self.db)
        .await?;

        let kyc_verification = if let Some(existing_verification) = existing {
            // Update existing verification
            sqlx::query_as::<_, KycVerification>(
                "UPDATE kyc_verifications SET 
                    identifier_hash = $1, 
                    status = $2, 
                    verification_data = $3, 
                    verified_at = $4, 
                    updated_at = NOW() 
                WHERE id = $5 
                RETURNING *",
            )
            .bind(identifier_hash)
            .bind(status)
            .bind(verification_data)
            .bind(if status == KycStatus::Verified {
                Some(Utc::now())
            } else {
                None
            })
            .bind(existing_verification.id)
            .fetch_one(&self.db)
            .await?
        } else {
            // Create new verification
            sqlx::query_as::<_, KycVerification>(
                "INSERT INTO kyc_verifications (
                    user_id, 
                    identifier_type, 
                    identifier_hash, 
                    status, 
                    verification_data,
                    verified_at
                ) VALUES ($1, $2, $3, $4, $5, $6) 
                RETURNING *",
            )
            .bind(user_id)
            .bind(identifier_type)
            .bind(identifier_hash)
            .bind(status)
            .bind(verification_data)
            .bind(if status == KycStatus::Verified {
                Some(Utc::now())
            } else {
                None
            })
            .fetch_one(&self.db)
            .await?
        };

        Ok(kyc_verification)
    }

    /// Update user's KYC identifier hash
    async fn update_user_kyc_hash(&self, user_id: Uuid, kyc_hash: &str) -> Result<(), AppError> {
        sqlx::query("UPDATE users SET kyc_identifier_hash = $1, updated_at = NOW() WHERE id = $2")
            .bind(kyc_hash)
            .bind(user_id)
            .execute(&self.db)
            .await?;

        Ok(())
    }

    /// Get user by ID
    async fn get_user(&self, user_id: Uuid) -> Result<User, AppError> {
        sqlx::query_as::<_, User>("SELECT * FROM users WHERE id = $1 AND status = 'active'")
            .bind(user_id)
            .fetch_optional(&self.db)
            .await?
            .ok_or_else(|| AppError::NotFoundError("User not found".to_string()))
    }
}

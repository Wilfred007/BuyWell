use crate::{
    config::Config,
    errors::AppError,
    models::auth::{
        AccountRecoveryResponse, AccountRecoverySession, Admin, AdminDto,
        CompleteAccountRecoveryResponse, CompleteSignupRequest, OtpResponse, TermiiEmailRequest,
        TermiiEmailResponse, TermiiInAppRequest, TermiiInAppResponse, TermiiVerifyRequest,
        TermiiVerifyResponse, User, UserDto,
    },
    services::{BloomFilterService, JwtService, OtpTrackingService, PhoneNormalizationService},
};
use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use chrono::{Duration, Utc};
use log::{debug, error, info, warn};
use rand::Rng;
use redis::Client as RedisClient;
use reqwest::Client;
use sqlx::{Execute, Pool, Postgres, QueryBuilder, Row};
use uuid::Uuid;

pub struct AuthService {
    db: Pool<Postgres>,
    config: Config,
    http_client: Client,
    tracking_service: OtpTrackingService,
}

impl AuthService {
    pub fn new(db: Pool<Postgres>, config: Config) -> Self {
        let tracking_service = OtpTrackingService::new(db.clone());
        Self {
            db,
            config,
            http_client: Client::new(),
            tracking_service,
        }
    }

    // User authentication methods
    pub async fn initiate_user_auth(
        &self,
        phone_number: String,
    ) -> Result<OtpResponse, AppError> {
        // Normalize phone number (ensure it has + prefix)
        let normalized_phone = if phone_number.starts_with('+') {
            phone_number.clone()
        } else {
            format!("+{}", phone_number)
        };

        // Check if user exists, if not create a new one
        let user = self.get_or_create_user(&normalized_phone).await?;

        // Calculate expiry time based on config
        let expires_at = Utc::now() + Duration::minutes(self.config.auth.otp_expiry_minutes as i64);

        // Send OTP via Termii API (this will also work in development mode)
        log::info!("[AuthService] Initiating OTP delivery for: {}", normalized_phone);
        let (pin_id, otp_code) = match self.send_otp_via_termii_in_app(&normalized_phone).await {
            Ok(res) => {
                log::info!("[AuthService] OTP sent successfully via Termii: pin_id={}", res.0);
                res
            },
            Err(e) => {
                // Fail closed: if the code cannot be delivered, do not fabricate
                // one. The old fallback stored "123456", which combined with the
 // OTP backdoor to allow login during any SMS outage.
                log::error!(
                    "[AuthService] OTP delivery failed for {}: {}",
                    normalized_phone, e
                );
                return Err(AppError::OtpError(
                    "Could not send the verification code. Please try again.".to_string(),
                ));
            }
        };

        // Save OTP to database with pin_id
        self.save_otp_with_pin_id(
            Some(user.id),
            None,
            &phone_number,
            &otp_code,
            &pin_id,
            "user_auth",
            expires_at,
        )
        .await?;

        Ok(OtpResponse {
            message: "OTP sent to your phone number".to_string(),
            expires_at,
            pin_id: Some(pin_id),
        })
    }

    pub async fn verify_user_otp(
        &self,
        phone_number: String,
        otp_code: String,
        pin_id: Option<String>,
    ) -> Result<(UserDto, String, bool), AppError> {
        // Validate phone number
        Self::validate_phone_number(&phone_number)?;

        // Get pin_id from parameter or from database
        let pin_id = if let Some(id) = pin_id {
            id
        } else {
            // Get latest OTP by phone number to retrieve pin_id
            sqlx::query_scalar::<_, Option<String>>(
                "SELECT id::text FROM otps WHERE phone_number = $1 AND otp_type = 'user_auth' AND verified = false ORDER BY created_at DESC LIMIT 1",
            )
            .bind(&phone_number)
            .fetch_optional(&self.db)
            .await?
            .flatten()
            .ok_or_else(|| AppError::OtpError("No active OTP found".to_string()))?
        };

        // Verify the submitted code against Termii — the real OTP provider.
        // There is no "default token" shortcut: every code is checked (Q-13
        // removed).
        info!("Verifying Termii OTP for pin_id: {}", pin_id);
        self.verify_otp_via_termii(&pin_id, &otp_code).await?;

        // Get user_id from the OTP record
        let user_id = sqlx::query_scalar::<_, Option<Uuid>>(
            "SELECT user_id FROM otps WHERE phone_number = $1 AND otp_type = 'user_auth' AND verified = false ORDER BY created_at DESC LIMIT 1",
        )
        .bind(&phone_number)
        .fetch_optional(&self.db)
        .await?
        .flatten()
        .ok_or_else(|| AppError::OtpError("No active OTP session found".to_string()))?;

        // Mark the OTP as verified in our database
        sqlx::query("UPDATE otps SET verified = true, updated_at = NOW() WHERE phone_number = $1 AND otp_type = 'user_auth' AND verified = false")
            .bind(&phone_number)
            .execute(&self.db)
            .await?;

        info!("OTP verified successfully for user_id: {}", user_id);

        let update_result = sqlx::query(
            "UPDATE users SET phone_verified = true, status = 'active' WHERE id = $1 AND (status = 'active' OR status = 'deleted')"
        )
            .bind(user_id)
            .execute(&self.db)
            .await;

        if let Err(e) = update_result {
            error!("Failed to update user's phone_verified status: {}", e);
            AppError::DatabaseError("Failed to update user's phone_verified status".to_string());
        } else {
            info!("Marked phone as verified for user with ID: {}", user_id);
        }

        // Store phone hash for contact matching
        if let Err(e) = self
            .store_phone_hash_for_contact_matching(user_id, &phone_number)
            .await
        {
            warn!("Failed to store phone hash for contact matching: {}", e);
            // Don't fail the authentication if this fails
        }

        let login_result =
            sqlx::query("INSERT INTO user_login_logs (user_id, login_at) VALUES ($1, NOW())")
                .bind(user_id)
                .execute(&self.db)
                .await;

        if let Err(e) = login_result {
            error!(
                "Failed to log login activity for user_id {}: {}",
                user_id, e
            );
        } else {
            info!("Logged login activity for user_id: {}", user_id);
        }

        // Get user details
        let user = self.get_user_by_id(user_id).await?;

        // Check if user existed before this verification by checking if they have completed signup
        // A user "exists" if they have set their first_name (indicating completed signup)
        let user_existed = user.first_name.is_some();

        // Generate JWT token
        let jwt_service = JwtService::new(
            self.config.auth.jwt_secret.clone(),
            self.config.auth.session_duration_hours,
        );
        let token = jwt_service.generate_user_token(user.id)?;

        // Create UserDto with store information
        let user_dto = UserDto::from_user_with_store(user, &self.db)
            .await
            .map_err(|e| AppError::DatabaseError(format!("Failed to fetch user store: {}", e)))?;

        Ok((user_dto, token, user_existed))
    }

    // Admin authentication methods
    pub async fn initiate_admin_auth(
        &self,
        _email: String,
        _password: String,
    ) -> Result<OtpResponse, AppError> {
        // Fail-closed: legacy admin OTP login is disabled until admin auth is
        // rebuilt on the new identity stack. The historical path accepted
        // guessable hardcoded OTP codes (Q-13) and is not safe to keep live.
        Err(AppError::OtpError(
            "Admin login is temporarily unavailable.".to_string(),
        ))
    }

    pub async fn verify_admin_otp(
        &self,
        _email: String,
        _otp_code: String,
        _pin_id: Option<String>,
    ) -> Result<(AdminDto, String), AppError> {
        // Fail-closed: see initiate_admin_auth. No OTP is accepted and no admin
        // token is minted until admin auth is rebuilt on the new stack (§2.3).
        Err(AppError::AuthenticationError(
            "Admin login is temporarily unavailable.".to_string(),
        ))
    }

    // Helper methods
    async fn get_or_create_user(&self, phone_number: &str) -> Result<User, AppError> {
        // Try to get existing user
        let existing_user =
            sqlx::query_as::<_, User>("SELECT * FROM users WHERE phone_number = $1")
                .bind(phone_number)
                .fetch_optional(&self.db)
                .await?;

        // If user exists, return it
        if let Some(user) = existing_user {
            return Ok(user);
        }

        // Otherwise, create a new user
        let new_user =
            sqlx::query_as::<_, User>("INSERT INTO users (phone_number) VALUES ($1) RETURNING *")
                .bind(phone_number)
                .fetch_one(&self.db)
                .await?;

        // Index the phone number for contact discovery (contacts/sync,
        // contacts/check) right away. Previously this only ever happened via
        // a standalone manual backfill binary that nothing scheduled, so any
        // user who signed up after the last manual run was invisible to
        // contact matching regardless of privacy settings. Best-effort: a
        // failure here must never block registration/login.
        self.index_phone_for_contact_discovery(new_user.id, phone_number)
            .await;

        Ok(new_user)
    }

    /// See the comment at its call site in `get_or_create_user`.
    async fn index_phone_for_contact_discovery(&self, user_id: Uuid, phone_number: &str) {
        let redis = match RedisClient::open(self.config.redis.url.clone()) {
            Ok(c) => c,
            Err(e) => {
                warn!(
                    "Failed to open Redis client for contact-discovery indexing (user {}): {}",
                    user_id, e
                );
                return;
            }
        };
        let contact_matching_service =
            crate::services::contact_matching_service::ContactMatchingService::new(
                self.db.clone(),
                redis,
            );
        if let Err(e) = contact_matching_service
            .store_user_phone_hash(user_id, phone_number)
            .await
        {
            warn!(
                "Failed to index phone hash for contact discovery (user {}): {}",
                user_id, e
            );
        }
    }

    pub async fn get_user_by_id(&self, user_id: Uuid) -> Result<User, AppError> {
        sqlx::query_as::<_, User>("SELECT * FROM users WHERE id = $1 AND status = 'active'")
            .bind(user_id)
            .fetch_optional(&self.db)
            .await?
            .ok_or_else(|| AppError::NotFoundError("User not found".to_string()))
    }

    async fn save_otp(
        &self,
        user_id: Option<Uuid>,
        admin_id: Option<Uuid>,
        phone_number: &str,
        otp_code: &str,
        otp_type: &str,
        expires_at: chrono::DateTime<Utc>,
    ) -> Result<(), AppError> {
        let otp_result = sqlx::query(
            r#"
            INSERT INTO otps (user_id, admin_id, phone_number, otp_code, otp_type, expires_at)
            VALUES ($1, $2, $3, $4, $5, $6)
            RETURNING id
            "#,
        )
        .bind(user_id)
        .bind(admin_id)
        .bind(phone_number)
        .bind(otp_code)
        .bind(otp_type)
        .bind(expires_at)
        .fetch_one(&self.db)
        .await?;

        let otp_id: Uuid = otp_result.get("id");

        // Log OTP generation for tracking
        if let Err(e) = self
            .tracking_service
            .log_otp_action(crate::services::otp_tracking_service::OtpTrackingRequest {
                otp_id,
                user_id,
                admin_id,
                action: "generated".to_string(),
                otp_code: Some(otp_code.to_string()),
                phone_number: Some(phone_number.to_string()),
                ip_address: None,
                user_agent: None,
                success: true,
                error_message: None,
                metadata: Some(serde_json::json!({
                    "otp_type": otp_type,
                    "expires_at": expires_at
                })),
            })
            .await
        {
            // Log error but don't fail the OTP generation
            error!("Failed to log OTP generation: {}", e);
        }

        Ok(())
    }

    // Save OTP with external pin_id from Termii
    async fn save_otp_with_pin_id(
        &self,
        user_id: Option<Uuid>,
        admin_id: Option<Uuid>,
        phone_number: &str,
        otp_code: &str,
        pin_id: &str,
        otp_type: &str,
        expires_at: chrono::DateTime<Utc>,
    ) -> Result<(), AppError> {
        // Generate UUID from pin_id string to ensure we have a fixed format
        // This is important because we need to query using this ID later
        let id = Uuid::parse_str(pin_id).unwrap_or_else(|_| Uuid::new_v4());

        info!(
            "Saving OTP with pin_id: {}, converted to UUID: {}",
            pin_id, id
        );

        sqlx::query(
            r#"
            INSERT INTO otps (id, user_id, admin_id, phone_number, otp_code, otp_type, expires_at)
            VALUES ($1, $2, $3, $4, $5, $6, $7)
            "#,
        )
        .bind(id)
        .bind(user_id)
        .bind(admin_id)
        .bind(phone_number)
        .bind(otp_code)
        .bind(otp_type)
        .bind(expires_at)
        .execute(&self.db)
        .await?;

        Ok(())
    }

    // Standard SMS sending via Termii
    async fn send_otp_via_termii(
        &self,
        phone_number: &str,
        otp_code: &str,
    ) -> Result<(), AppError> {
        // Development mode: Skip Termii SMS API
        info!(
            "Development mode: SMS OTP {} for {} (not actually sent)",
            otp_code, phone_number
        );
        return Ok(());

        // Production mode: Uncomment below for Termii SMS API
        /*
        let message = format!(
            "Your OTP is {}. It expires in {} minutes.",
            otp_code, self.config.auth.otp_expiry_minutes
        );

        // Format phone number for Termii - ensure it doesn't have + prefix
        let formatted_number = if phone_number.starts_with('+') {
            phone_number[1..].to_string()
        } else {
            phone_number.to_string()
        };

        info!("Sending SMS to formatted number: {}", formatted_number);

        let request = TermiiSmsRequest {
            api_key: self.config.termii.api_key.clone(),
            to: formatted_number,
            from: "KudiCall".to_string(),
            sms: message,
            channel: "generic".to_string(),
        };

        let url = format!("{}/api/sms/send", self.config.termii.base_url);

        let response = self
            .http_client
            .post(&url)
            .json(&request)
            .send()
            .await
            .map_err(|e| {
                AppError::ExternalServiceError(format!("Failed to send SMS: {}", e))
            })?;

        if !response.status().is_success() {
            let error_text = response.text().await.unwrap_or_default();
            error!("Termii API error: {}", error_text);
            return Err(AppError::ExternalServiceError(format!(
                "Termii API error: {}",
                error_text
            )));
        }

        let sms_response: TermiiSmsResponse = response.json().await.map_err(|e| {
            AppError::SerializationError(format!("Failed to parse Termii response: {}", e))
        })?;

        if let Some(code) = &sms_response.code {
            if code != "ok" {
                return Err(AppError::ExternalServiceError(format!(
                    "Termii API error: {}",
                    sms_response.message
                )));
            }
        }

        info!("OTP sent successfully to {}", phone_number);
        Ok(())
        */
    }

    /// Maps Termii API error response to a user-friendly message.
    fn termii_error_to_user_message(error_text: &str) -> String {
        if error_text.contains("Country Inactive") {
            return "SMS is not available for this country. Please contact support to activate it."
                .to_string();
        }
        if error_text.contains("Invalid phone number") || error_text.contains("invalid") {
            return "Invalid phone number. Please check and try again.".to_string();
        }
        if error_text.contains("Insufficient balance") || error_text.contains("balance") {
            return "SMS service is temporarily unavailable. Please try again later.".to_string();
        }
        // Try to extract inner "message" from Termii's nested JSON (e.g. 500 with embedded 400 message)
        if let Some(inner) = error_text.split("\"message\":").nth(1) {
            if let Some(end) = inner.find("\",\"") {
                let msg = inner[1..end].trim_matches('"');
                if !msg.is_empty() && msg.len() < 200 {
                    return msg.replace("\\\"", "\"");
                }
            }
        }
        "Unable to send verification code. Please try again later.".to_string()
    }

    // Send OTP via Termii In-App API (COMMENTED OUT FOR DEVELOPMENT)
    async fn send_otp_via_termii_in_app(
        &self,
        phone_number: &str,
    ) -> Result<(String, String), AppError> {
        // Format the message with placeholder
        let placeholder = self.config.termii.pin_placeholder.clone();
        let message_text = format!(
            "Your verification code is {}. It expires in {} minutes.",
            placeholder, self.config.auth.otp_expiry_minutes
        );

        // Format phone number for Termii - ensure it doesn't have + prefix
        let formatted_number = if phone_number.starts_with('+') {
            phone_number[1..].to_string()
        } else {
            phone_number.to_string()
        };

        info!("Sending OTP to formatted number: {}", formatted_number);

        let request = TermiiInAppRequest {
            api_key: self.config.termii.api_key.clone(),
            message_type: self.config.termii.message_type.clone(),
            to: formatted_number,
            from: self.config.termii.from.clone(),
            channel: self.config.termii.channel.clone(),
            pin_attempts: self.config.termii.pin_attempts,
            pin_time_to_live: self.config.auth.otp_expiry_minutes,
            pin_length: self.config.termii.pin_length,
            pin_placeholder: placeholder,
            message_text,
            pin_type: self.config.termii.pin_type.clone(),
        };

        let url = format!("{}/api/sms/otp/send", self.config.termii.base_url);
        log::info!("[AuthService] DEBUG: Sending request to URL: '{}'", url);

        let response = match self
            .http_client
            .post(&url)
            .json(&request)
            .send()
            .await
        {
            Ok(res) => {
                log::info!("[AuthService] Termii request sent, status: {}", res.status());
                res
            },
            Err(e) => {
                log::error!("[AuthService] Network/DNS error calling Termii: {:?}", e);
                return Err(AppError::ExternalServiceError(format!("Network error: {}", e)));
            }
        };

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response.text().await.unwrap_or_default();
            log::error!("[AuthService] Termii API returned error status {}: {}", status, error_text);
            let user_message = Self::termii_error_to_user_message(&error_text);
            return Err(AppError::ExternalServiceError(user_message));
        }

        let otp_response: TermiiInAppResponse = match response.json().await {
            Ok(res) => res,
            Err(e) => {
                log::error!("[AuthService] Failed to parse Termii JSON response: {}", e);
                return Err(AppError::SerializationError(format!("Failed to parse Termii response: {}", e)));
            }
        };

        // Get the pin_id from the response
        let pin_id = match otp_response.pin_id {
            Some(id) => id,
            None => {
                let error_msg = otp_response.message.unwrap_or_else(|| "Unknown error".to_string());
                log::error!("[AuthService] Termii response missing pin_id. Status: {:?}, Message: {}", otp_response.status, error_msg);
                return Err(AppError::ExternalServiceError(format!("Termii error: {}", error_msg)));
            }
        };

        // Also check status if present
        if let Some(status) = otp_response.status {
            if status != "success" && status != "200" && !status.is_empty() && status != "pending" {
                log::warn!("[AuthService] Termii response status is not success: {}", status);
                // We'll still try to proceed if pin_id is present, but log a warning
            }
        }

        // The in-app flow verifies against Termii by pin_id, so this stored code
        // is never consulted — but it must not be a fixed literal (§2.3).
        let otp_code = Self::generate_numeric_otp();

        info!(
            "OTP sent successfully to {} with pin_id {}",
            phone_number, pin_id
        );
        Ok((pin_id, otp_code))
    }

    // Send OTP via Termii Email API
    async fn send_otp_via_termii_email(
        &self,
        email: &str,
        otp_code: &str,
    ) -> Result<String, AppError> {
        // Development mode: Skip Termii Email API and generate dummy pin_id
        // Note: Using default OTP tokens (any of the 11 predefined tokens will work)
        // let pin_id = format!("dev_email_{}", Uuid::new_v4());
        // info!("Development mode: Email OTP {} for {} with pin_id {} (Default tokens: any of 11 predefined tokens will work)", otp_code, email, pin_id);
        // return Ok(pin_id);

        // // Production mode: Uncomment below for Termii Email API

        // info!("Sending email OTP to: {}", email);

        let request = TermiiEmailRequest {
            api_key: self.config.termii.api_key.clone(),
            email_address: email.to_string(),
            code: otp_code.to_string(),
            email_configuration_id: self.config.termii.email_configuration_id.clone(),
        };

        let url = format!("{}/api/email/otp/send", self.config.termii.base_url);

        let response = self
            .http_client
            .post(&url)
            .json(&request)
            .send()
            .await
            .map_err(|e| {
                AppError::ExternalServiceError(format!("Failed to send email OTP: {}", e))
            })?;

        if !response.status().is_success() {
            let error_text = response.text().await.unwrap_or_default();
            error!("Termii Email API error: {}", error_text);
            return Err(AppError::ExternalServiceError(format!(
                "Termii Email OTP error: {}",
                error_text
            )));
        }

        let response_text = response.text().await.map_err(|e| {
            AppError::SerializationError(format!("Failed to get response text: {}", e))
        })?;

        // Parse the response manually to handle potential JSON format issues
        let email_response: TermiiEmailResponse =
            serde_json::from_str(&response_text).map_err(|e| {
                AppError::SerializationError(format!(
                    "Failed to parse Termii email response: {}",
                    e
                ))
            })?;

        // Check if the API call was successful
        if let Some(code) = &email_response.code {
            if code != "ok" {
                return Err(AppError::ExternalServiceError(format!(
                    "Termii Email API error: {}",
                    email_response.message
                )));
            }
        }

        // For email OTP, we'll generate a unique pin_id locally since the API doesn't return one
        let pin_id = Uuid::new_v4().to_string();

        info!(
            "OTP sent successfully to email {} with generated pin_id {}",
            email, pin_id
        );
        Ok(pin_id)
    }

    // Verify OTP via Termii API
    async fn verify_otp_via_termii(&self, pin_id: &str, otp_code: &str) -> Result<(), AppError> {
        let request = TermiiVerifyRequest {
            api_key: self.config.termii.api_key.clone(),
            pin_id: pin_id.to_string(),
            pin: otp_code.to_string(),
        };

        let url = format!("{}/api/sms/otp/verify", self.config.termii.base_url);

        let response = self
            .http_client
            .post(&url)
            .json(&request)
            .send()
            .await
            .map_err(|e| AppError::ExternalServiceError(format!("Failed to verify OTP: {}", e)))?;

        if !response.status().is_success() {
            let error_text = response.text().await.unwrap_or_default();
            error!("Termii API error: {}", error_text);
            return Err(AppError::ExternalServiceError(format!(
                "Termii OTP verification error: {}",
                error_text
            )));
        }

        let verify_response: TermiiVerifyResponse = response.json().await.map_err(|e| {
            AppError::SerializationError(format!(
                "Failed to parse Termii verification response: {}",
                e
            ))
        })?;

        // Check if verification was successful
        // Handle both string "true" and boolean true values from the API
        if let Some(verified_value) = &verify_response.verified {
            // Check if it's a string "true" or a boolean true
            let is_verified = match verified_value {
                serde_json::Value::String(s) if s == "true" => true,
                serde_json::Value::Bool(b) if *b => true,
                _ => false,
            };

            if is_verified {
                info!("OTP verified successfully for pin_id {}", pin_id);
                return Ok(());
            }
        }

        Err(AppError::OtpError("Invalid OTP code".to_string()))
    }

    /// Generate a real random 6-digit numeric OTP.
    ///
    /// `100000..=999999` is always six digits (no padding) and excludes
    /// `000000`. This replaces the historical Q-13 backdoor, where OTPs were
 /// drawn from a fixed set of guessable codes.
    fn generate_numeric_otp() -> String {
        let mut rng = rand::thread_rng();
        let otp: u32 = rng.gen_range(100_000..=999_999);
        otp.to_string()
    }

    fn generate_otp(&self) -> String {
        Self::generate_numeric_otp()
    }

    /// Associated function (not `&self`) so it can be reused outside
    /// `AuthService` — e.g. by the offline-contact-calling dial path, which
    /// validates a phone number that never becomes a registered user.
    pub(crate) fn validate_phone_number(phone_number: &str) -> Result<(), AppError> {
        // Remove any whitespace and common separators
        let cleaned_number = phone_number.replace([' ', '-', '(', ')', '+'], "");

        // Check if the cleaned number contains only digits
        if !cleaned_number.chars().all(|c| c.is_ascii_digit()) {
            return Err(AppError::ValidationError(
                "Phone number must contain only digits".to_string(),
            ));
        }

        // Check length - should be between 10-15 digits for international numbers
        if cleaned_number.len() < 10 {
            return Err(AppError::ValidationError(
                "Phone number is too short. Must be at least 10 digits".to_string(),
            ));
        }

        if cleaned_number.len() > 15 {
            return Err(AppError::ValidationError(
                "Phone number is too long. Must be at most 15 digits".to_string(),
            ));
        }

        // Additional validation for Nigerian numbers (234 prefix)
        if cleaned_number.starts_with("234") {
            // Nigerian numbers should be 13 digits total (234 + 10 digits)
            if cleaned_number.len() != 13 {
                return Err(AppError::ValidationError(
                    "Invalid phone number format. Should be 10 digits".to_string(),
                ));
            }

            // Check if it's a valid Nigerian mobile prefix after 234
            let mobile_part = &cleaned_number[3..];
            if !mobile_part.starts_with(['7', '8', '9']) {
                return Err(AppError::ValidationError(
                    "Invalid mobile number. Must start with 7, 8, or 9 after country code"
                        .to_string(),
                ));
            }
        }

        info!("Phone number validation passed for: {}", cleaned_number);
        Ok(())
    }

    fn verify_password(&self, password: &str, password_hash: &str) -> Result<(), AppError> {
        info!("Verifying password: Attempting to parse hash");

        let parsed_hash = match PasswordHash::new(password_hash) {
            Ok(hash) => {
                info!("Hash parsed successfully");
                hash
            }
            Err(e) => {
                error!("Failed to parse hash: {}", e);
                return Err(AppError::AuthenticationError(
                    "Invalid password hash format".to_string(),
                ));
            }
        };

        info!("Verifying password against hash");
        match Argon2::default().verify_password(password.as_bytes(), &parsed_hash) {
            Ok(_) => {
                info!("Password verified successfully");
                Ok(())
            }
            Err(e) => {
                error!("Password verification failed: {}", e);
                Err(AppError::AuthenticationError(
                    "Invalid password".to_string(),
                ))
            }
        }
    }

    pub fn hash_password(&self, password: &str) -> Result<String, AppError> {
        let salt = SaltString::generate(&mut OsRng);
        let argon2 = Argon2::default();
        let password_hash = argon2
            .hash_password(password.as_bytes(), &salt)
            .map_err(|e| AppError::InternalServerError(format!("Failed to hash password: {}", e)))?
            .to_string();

        Ok(password_hash)
    }

    pub async fn complete_user_signup(
        &self,
        user_id: Uuid,
        request: CompleteSignupRequest,
    ) -> Result<UserDto, AppError> {
        info!("Attempting to complete signup for user_id: {}", user_id);

        // Transaction PIN validation
        let (is_pin_valid, pin_error) =
            crate::utils::validation::validate_transaction_pin(&request.transaction_pin);
        if !is_pin_valid {
            return Err(AppError::ValidationError(
                pin_error.unwrap_or("Invalid PIN format".to_string()),
            ));
        }


        // 2. Hash the Transaction PIN
        let pin_hash = self.hash_password(&request.transaction_pin)?;
        info!("PIN hashed successfully for user_id: {}", user_id);

        // 3. Update the User Record in DB
        let updated_user = sqlx::query_as::<_, User>(
            r#"
            UPDATE users
            SET
                first_name = $1,
                last_name = $2,
                transaction_pin_hash = $3,
                country = $4,
                state = $5,
                city = $6,
                profile_image_id = $7,
                gender = $8,
                -- Add other fields from request here if needed: state = $5, city = $6 etc.
                updated_at = NOW()
            WHERE id = $9
            -- Optionally add: AND phone_verified = true AND transaction_pin_hash IS NULL
            -- to ensure this can only be done once and after phone verification.
            RETURNING *
            "#,
        )
        .bind(&request.first_name)
        .bind(&request.last_name)
        .bind(pin_hash)
        .bind(&request.country)
        .bind(&request.state)
        .bind(&request.city)
        .bind(&request.profile_image_id)
        .bind(&request.gender)
        .bind(user_id)
        // bind additional parameters here
        .fetch_one(&self.db)
        .await;

        match updated_user {
            Ok(user) => {
                info!("Successfully completed signup for user_id: {}", user_id);
                // Create UserDto with store information
                let user_dto = UserDto::from_user_with_store(user, &self.db)
                    .await
                    .map_err(|e| {
                        AppError::DatabaseError(format!("Failed to fetch user store: {}", e))
                    })?;
                Ok(user_dto)
            }
            Err(sqlx::Error::RowNotFound) => {
                error!(
                    "User not found during signup completion for user_id: {}",
                    user_id
                );
                Err(AppError::NotFoundError(
                    "User not found or cannot complete signup.".to_string(),
                ))
            }
            Err(e) => {
                error!(
                    "Database error during signup completion for user_id {}: {}",
                    user_id, e
                );
                // Check for unique constraint violations specifically if needed
                if let sqlx::Error::Database(db_err) = &e {
                    if let Some(code) = db_err.code() {
                        if code == "23505" {
                            // Unique violation code for PostgreSQL
                            // Check constraint name if possible to distinguish username vs email
                            if db_err.message().contains("users_username_key") {
                                return Err(AppError::ConflictError(
                                    "Username already taken".to_string(),
                                ));
                            }
                            if db_err.message().contains("users_email_key") {
                                return Err(AppError::ConflictError(
                                    "Email already registered".to_string(),
                                ));
                            }
                        }
                    }
                }
                Err(AppError::DatabaseError(format!(
                    "Failed to update user profile: {}",
                    e
                )))
            }
        }
    }

    // User sets a new transaction pin
    pub async fn set_transaction_pin(&self, user_id: Uuid, pin: String) -> Result<(), AppError> {
        // Validate pin (e.g., length, numeric, etc.)
        if pin.len() < 6 || !pin.chars().all(|c| c.is_ascii_digit()) {
            info!(
                "Invalid PIN format for user_id: {} - PIN must be at least 6 digits",
                user_id
            );
            return Err(AppError::ValidationError(
                "PIN must be at least 6 digits".to_string(),
            ));
        }
        // Hash the pin
        let salt = SaltString::generate(&mut OsRng);
        let argon2 = Argon2::default();
        let pin_hash = argon2
            .hash_password(pin.as_bytes(), &salt)
            .map_err(|_| AppError::InternalServerError("Failed to hash pin".to_string()))?
            .to_string();
        // Update user in DB
        sqlx::query!(
            "UPDATE users SET transaction_pin_hash = $1, updated_at = NOW() WHERE id = $2",
            pin_hash,
            user_id
        )
        .execute(&self.db)
        .await?;
        Ok(())
    }

    // User adds or updates email
    pub async fn add_email(&self, user_id: Uuid, email: String) -> Result<UserDto, AppError> {
        // Basic email validation
        if !email.contains('@') || email.len() < 5 {
            info!("Invalid email format for user_id: {} - Email must contain '@' and be at least 5 characters long", user_id);
            return Err(AppError::ValidationError(
                "Invalid email address".to_string(),
            ));
        }
        // Update user in DB
        let user = sqlx::query_as::<_, User>(
            r#"UPDATE users SET email = $1, updated_at = NOW() WHERE id = $2 RETURNING *"#,
        )
        .bind(email)
        .bind(user_id)
        .fetch_one(&self.db)
        .await?;

        // Create UserDto with store information
        let user_dto = UserDto::from_user_with_store(user, &self.db)
            .await
            .map_err(|e| AppError::DatabaseError(format!("Failed to fetch user store: {}", e)))?;

        Ok(user_dto)
    }

    pub async fn is_username_available(&self, username: &str) -> Result<bool, AppError> {
        let exists =
            sqlx::query_scalar::<_, Option<i32>>("SELECT 1 FROM users WHERE username = $1 LIMIT 1")
                .bind(username)
                .fetch_optional(&self.db)
                .await?;

        Ok(exists.is_none())
    }

    pub async fn update_user(
        &self,
        user_id: Uuid,
        update: crate::handlers::user_handler::UpdateUserRequest,
    ) -> Result<UserDto, AppError> {
        let mut qb: QueryBuilder<Postgres> = QueryBuilder::new("UPDATE users SET ");
        let mut updated_fields_count = 0;

        // Helper macro or function could abstract the repetitive pattern, but inline is clear too
        macro_rules! add_field {
            ($field_name:expr, $field_value:expr) => {
                if updated_fields_count > 0 {
                    qb.push(", "); // Add comma BEFORE adding the next field if it's not the first
                }
                qb.push($field_name); // Push "column_name = "
                qb.push_bind($field_value); // Bind the value
                updated_fields_count += 1;
                info!(
                    "Preparing {} update for user_id: {}",
                    stringify!($field_name).split('.').last().unwrap_or("field"),
                    user_id
                ); // Log intent
            };
        }

        if let Some(ref first_name) = update.first_name {
            add_field!("first_name = ", first_name);
        }
        if let Some(ref last_name) = update.last_name {
            add_field!("last_name = ", last_name);
        }
        if let Some(ref email) = update.email {
            add_field!("email = ", email);
        }
        if let Some(ref country) = update.country {
            add_field!("country = ", country);
        }
        if let Some(ref state) = update.state {
            add_field!("state = ", state);
        }
        if let Some(ref city) = update.city {
            add_field!("city = ", city);
        }
        if let Some(ref website) = update.website {
            add_field!("website = ", website);
        }
        if let Some(ref profile_image_id) = update.profile_image_id {
            add_field!("profile_image_id = ", profile_image_id);
        }

        // Check if any fields were actually provided for update
        if updated_fields_count == 0 {
            warn!("No fields provided for update for user_id: {}", user_id);
            return Err(AppError::BadRequestError(
                "No fields provided for update".to_string(),
            ));
        }

        // Always update the timestamp - Add comma if other fields were updated
        if updated_fields_count > 0 {
            qb.push(", ");
        }
        qb.push("updated_at = NOW()");

        // Add the WHERE clause
        qb.push(" WHERE id = ");
        qb.push_bind(user_id);

        // Add RETURNING clause
        qb.push(" RETURNING *"); // Or specific columns

        // Build the final query
        let sql_query = qb.build_query_as::<User>();

        let final_sql = sql_query.sql();
        debug!("Executing SQL for user {}: {}", user_id, final_sql);

        // Execute the query
        let updated_user = sql_query.fetch_one(&self.db).await.map_err(|e| {
            error!(
                "Database error executing update for user {}: {}. SQL: {}",
                user_id, e, final_sql
            );
            if let Some(db_err) = e.as_database_error() {
                error!("Database error details: {:?}", db_err);
            }
            AppError::DatabaseError(e.to_string())
        })?;

        info!("User {} updated successfully.", user_id);
        Ok(UserDto::from_user_with_store(updated_user, &self.db).await?)
    }

    pub async fn delete_user_account(&self, user_id: Uuid) -> Result<(), AppError> {
        info!("Starting account deletion process for user {}", user_id);

        // First, verify user exists and is not already deleted
        let user =
            sqlx::query_as::<_, User>("SELECT * FROM users WHERE id = $1 AND status != 'deleted'")
                .bind(user_id)
                .fetch_optional(&self.db)
                .await?;

        if user.is_none() {
            return Err(AppError::NotFoundError(
                "User not found or already deleted".to_string(),
            ));
        }

        let mut tx =
            self.db.begin().await.map_err(|e| {
                AppError::DatabaseError(format!("Failed to start transaction: {}", e))
            })?;

        // Clean up wallets (they don't have ON DELETE CASCADE)
        let wallet_count =
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM wallets WHERE user_id = $1")
                .bind(user_id)
                .fetch_one(&mut *tx)
                .await?;

        if wallet_count > 0 {
            info!("Deleting {} wallet(s) for user {}", wallet_count, user_id);
            sqlx::query("DELETE FROM wallets WHERE user_id = $1")
                .bind(user_id)
                .execute(&mut *tx)
                .await
                .map_err(|e| {
                    error!("Failed to delete wallets for user {}: {}", user_id, e);
                    AppError::DatabaseError(format!("Failed to delete user wallets: {}", e))
                })?;
        }

        // Clean up wallet transactions
        let transaction_count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM wallet_transactions WHERE user_id = $1",
        )
        .bind(user_id)
        .fetch_one(&mut *tx)
        .await?;

        if transaction_count > 0 {
            info!(
                "Deleting {} wallet transaction(s) for user {}",
                transaction_count, user_id
            );
            sqlx::query("DELETE FROM wallet_transactions WHERE user_id = $1")
                .bind(user_id)
                .execute(&mut *tx)
                .await
                .map_err(|e| {
                    error!(
                        "Failed to delete wallet transactions for user {}: {}",
                        user_id, e
                    );
                    AppError::DatabaseError(format!("Failed to delete wallet transactions: {}", e))
                })?;
        }

        // Mark stores as deleted (soft delete stores owned by user)
        let store_count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM stores WHERE owner_id = $1 AND status != 'deleted'",
        )
        .bind(user_id)
        .fetch_one(&mut *tx)
        .await?;

        if store_count > 0 {
            info!(
                "Marking {} store(s) as deleted for user {}",
                store_count, user_id
            );
            sqlx::query(
                "UPDATE stores SET status = 'deleted', updated_at = NOW() WHERE owner_id = $1 AND status != 'deleted'"
            )
            .bind(user_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                error!("Failed to mark stores as deleted for user {}: {}", user_id, e);
                AppError::DatabaseError(format!("Failed to delete user stores: {}", e))
            })?;
        }

        // Now update the user record (soft delete)
        let result = sqlx::query(
            r#"
            UPDATE users
            SET status = 'deleted',
                updated_at = NOW(),
                suspension_reason = NULL,
                first_name = NULL,
                last_name = NULL,
                email = NULL,
                email_verified = false,
                phone_verified = false,
                profile_image_id = NULL,
                country = NULL,
                state = NULL,
                city = NULL,
                website = NULL,
                transaction_pin_hash = NULL,
                device_token = NULL,
                device_info = NULL,
                settings = NULL,
                kyc_identifier_hash = NULL
            WHERE id = $1 AND status != 'deleted'
            "#,
        )
        .bind(user_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            error!("Failed to mark user {} as deleted: {}", user_id, e);
            AppError::DatabaseError(format!("Failed to delete user account: {}", e))
        })?;

        if result.rows_affected() == 0 {
            if let Err(err) = tx.rollback().await {
                warn!(
                    "Failed to rollback transaction after missing user {} deletion: {}",
                    user_id, err
                );
            }
            return Err(AppError::NotFoundError(
                "User not found or already deleted".to_string(),
            ));
        }

        tx.commit().await.map_err(|e| {
            error!(
                "Failed to commit delete transaction for user {}: {}",
                user_id, e
            );
            AppError::DatabaseError("Failed to finalize account deletion".to_string())
        })?;

        info!(
            "User {} account deleted successfully. Cleaned up: {} wallet(s), {} transaction(s), {} store(s)",
            user_id, wallet_count, transaction_count, store_count
        );
        Ok(())
    }

    pub async fn search_users(&self, search: String) -> Result<Vec<User>, AppError> {
        let pattern = format!("%{}%", search);
        let users = sqlx::query_as::<_, User>(
            r#"
            SELECT * FROM users
            WHERE
                (first_name ILIKE $1 OR last_name ILIKE $1 OR email ILIKE $1 OR phone_number ILIKE $1)
                AND status = 'active'
            ORDER BY created_at DESC
            LIMIT 50
            "#
        )
        .bind(&pattern)
        .fetch_all(&self.db)
        .await?;
        Ok(users)
    }

    pub async fn invalidate_token(&self, token: &str) -> Result<(), AppError> {
        // Validate the token first to ensure it's a valid JWT
        let jwt_service = JwtService::new(
            self.config.auth.jwt_secret.clone(),
            self.config.auth.session_duration_hours,
        );

        // This will return an error if the token is invalid
        let token_data = jwt_service.validate_token(token)?;

        // Extract token claims
        let claims = token_data.claims;

        // Calculate token expiry time (in seconds since UNIX epoch)
        let exp = claims.exp;

        // Store the token in Redis blacklist with expiry matching the token's original expiry
        let mut redis_conn = redis::Client::open(self.config.redis.url.as_str())
            .map_err(|e| AppError::DatabaseError(format!("Redis connection error: {}", e)))?
            .get_async_connection()
            .await
            .map_err(|e| AppError::DatabaseError(format!("Redis connection error: {}", e)))?;

        // Use token as key in the blacklist
        let key = format!("blacklist:token:{}", token);

        // Current timestamp in seconds
        let now = chrono::Utc::now().timestamp();

        // Calculate remaining TTL (in seconds)
        let ttl = if exp > now as i64 {
            (exp as i64 - now) as usize
        } else {
            // Token already expired, but we'll still blacklist it for a short time
            300 // 5 minutes
        };

        // Add to blacklist with expiry
        let _: () = redis::cmd("SET")
            .arg(&key)
            .arg("1") // Value doesn't matter, just need the key
            .arg("EX")
            .arg(ttl)
            .query_async(&mut redis_conn)
            .await
            .map_err(|e| AppError::DatabaseError(format!("Redis error: {}", e)))?;

        info!("Token blacklisted successfully: {}", key);

        Ok(())
    }

    pub async fn initiate_pin_reset(&self, phone_number: String) -> Result<OtpResponse, AppError> {
        // Validate phone number
        Self::validate_phone_number(&phone_number)?;

        // Check if user exists
        let user = self.get_user_by_phone(&phone_number).await?;

        // Calculate expiry time
        let expires_at = Utc::now() + Duration::minutes(self.config.auth.otp_expiry_minutes as i64);

        // Send OTP via Termii In-App API with fallback
        let (pin_id, otp_code) = match self.send_otp_via_termii_in_app(&phone_number).await {
            Ok(res) => res,
            Err(e) => {
                // Fail closed: never fall back to a fixed "123456" code (§2.3).
                log::error!("[AuthService] Pin reset OTP delivery failed: {}", e);
                return Err(AppError::OtpError(
                    "Could not send the verification code. Please try again.".to_string(),
                ));
            }
        };

        // Save OTP to database with pin_id, type "pin_reset"
        self.save_otp_with_pin_id(
            Some(user.id),
            None,
            &phone_number,
            &otp_code,
            &pin_id,
            "pin_reset",
            expires_at,
        )
        .await?;

        Ok({
            OtpResponse {
                message: "OTP sent successfully".to_string(),
                expires_at,
                pin_id: Some(pin_id),
            }
        })
    }

    pub async fn verify_pin_reset(&self, pin_id: String, code: String) -> Result<Uuid, AppError> {
        // Validate code
        let (is_otp_valid, otp_err) = crate::utils::validation::validate_otp(&code);
        if !is_otp_valid {
            return Err(AppError::ValidationError(
                otp_err.unwrap_or("Invalid code".to_string()),
            ));
        }

        // Find OTP record (get pin_id and user_id)
        let uuid_pin_id = Uuid::parse_str(&pin_id)
            .map_err(|_| AppError::OtpError("Invalid pin_id".to_string()))?;

        let otp_row = sqlx::query!(
            "SELECT user_id, id FROM otps WHERE id = $1 AND otp_type = 'pin_reset' AND verified = false AND expires_at > NOW()",
            uuid_pin_id
        )
        .fetch_optional(&self.db)
        .await?;

        let otp =
            otp_row.ok_or_else(|| AppError::OtpError("Invalid or expired code".to_string()))?;

        // Verify OTP via Termii
        self.verify_otp_via_termii(&pin_id, &code).await?;

        // Mark OTP as verified
        sqlx::query!(
            "UPDATE otps SET verified = true, updated_at = NOW() WHERE id = $1",
            otp.id
        )
        .execute(&self.db)
        .await?;

        // Return user_id for later use in reset
        otp.user_id.ok_or_else(|| {
            AppError::ValidationError("OTP record has no associated user_id".to_string())
        })
    }

    pub async fn reset_transaction_pin(&self, user_id: Uuid, pin: String) -> Result<(), AppError> {
        // Validate pin
        let (is_valid, err) = crate::utils::validation::validate_transaction_pin(&pin);
        if !is_valid || pin.len() != 6 {
            return Err(AppError::ValidationError(
                err.unwrap_or("PIN must be exactly 6 digits".to_string()),
            ));
        }

        // Hash the pin
        let salt = SaltString::generate(&mut OsRng);
        let argon2 = Argon2::default();
        let pin_hash = argon2
            .hash_password(pin.as_bytes(), &salt)
            .map_err(|_| AppError::InternalServerError("Failed to hash pin".to_string()))?
            .to_string();

        // Update user's pin
        sqlx::query!(
            "UPDATE users SET transaction_pin_hash = $1, updated_at = NOW() WHERE id = $2",
            pin_hash,
            user_id
        )
        .execute(&self.db)
        .await?;

        Ok(())
    }

    pub async fn verify_transaction_pin(
        &self,
        user_id: Uuid,
        pin: String,
    ) -> Result<bool, AppError> {
        // Validate pin format
        let (is_valid, err) = crate::utils::validation::validate_transaction_pin(&pin);
        if !is_valid {
            return Err(AppError::ValidationError(
                err.unwrap_or("Invalid PIN format".to_string()),
            ));
        }

        // Get user's stored PIN hash
        let user = sqlx::query!(
            "SELECT transaction_pin_hash FROM users WHERE id = $1",
            user_id
        )
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| AppError::NotFoundError("User not found".to_string()))?;

        // Check if user has a PIN set
        let pin_hash = user.transaction_pin_hash.ok_or_else(|| {
            AppError::ValidationError("Transaction PIN not set for this user".to_string())
        })?;

        // Verify PIN using Argon2
        info!("Verifying transaction PIN for user_id: {}", user_id);

        let parsed_hash = match PasswordHash::new(&pin_hash) {
            Ok(hash) => {
                info!("Transaction PIN hash parsed successfully");
                hash
            }
            Err(e) => {
                error!("Failed to parse transaction PIN hash: {}", e);
                return Err(AppError::InternalServerError(
                    "Invalid PIN hash format".to_string(),
                ));
            }
        };

        match Argon2::default().verify_password(pin.as_bytes(), &parsed_hash) {
            Ok(_) => {
                info!(
                    "Transaction PIN verified successfully for user_id: {}",
                    user_id
                );
                Ok(true)
            }
            Err(e) => {
                info!(
                    "Transaction PIN verification failed for user_id: {}: {}",
                    user_id, e
                );
                Ok(false)
            }
        }
    }

    async fn get_user_by_phone(&self, phone_number: &str) -> Result<User, AppError> {
        let user = sqlx::query_as::<_, User>("SELECT * FROM users WHERE phone_number = $1")
            .bind(phone_number)
            .fetch_optional(&self.db)
            .await?
            .ok_or_else(|| AppError::NotFoundError("User not found".to_string()))?;
        Ok(user)
    }

    // Account recovery methods
    pub async fn initiate_account_recovery(
        &self,
        email: String,
    ) -> Result<AccountRecoveryResponse, AppError> {
        // Find user by email
        let user = sqlx::query_as::<_, User>(
            "SELECT * FROM users WHERE email = $1 AND email_verified = true",
        )
        .bind(&email)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| {
            AppError::NotFoundError("No verified account found with this email".to_string())
        })?;

        // Check for existing active recovery session
        let existing_session = sqlx::query_as::<_, AccountRecoverySession>(
            "SELECT * FROM account_recovery_sessions WHERE user_id = $1 AND completed = false AND expires_at > NOW()"
        )
        .bind(user.id)
        .fetch_optional(&self.db)
        .await?;

        if existing_session.is_some() {
            return Err(AppError::ValidationError(
                "An active recovery session already exists for this account".to_string(),
            ));
        }

        // Generate OTP
        let otp_code = self.generate_otp();

        // Send OTP via Termii email
        self.send_otp_via_termii_email(&email, &otp_code).await?;

        // Create recovery session
        let expires_at = Utc::now() + Duration::hours(1); // 1 hour expiry
        let recovery_session = sqlx::query_as::<_, AccountRecoverySession>(
            "INSERT INTO account_recovery_sessions (user_id, email, expires_at) VALUES ($1, $2, $3) RETURNING *"
        )
        .bind(user.id)
        .bind(&email)
        .bind(expires_at)
        .fetch_one(&self.db)
        .await?;

        // Save OTP to database
        self.save_otp(
            Some(user.id),
            None,
            &email, // Use email as identifier for email OTP
            &otp_code,
            "email_recovery",
            Utc::now() + Duration::minutes(self.config.auth.otp_expiry_minutes as i64),
        )
        .await?;

        Ok(AccountRecoveryResponse {
            message: "Recovery OTP sent to your email".to_string(),
            recovery_session_id: Some(recovery_session.id.to_string()),
            pin_id: None,
        })
    }

    pub async fn verify_recovery_email_otp(
        &self,
        email: String,
        otp_code: String,
    ) -> Result<AccountRecoveryResponse, AppError> {
        // Find active recovery session
        let mut recovery_session = sqlx::query_as::<_, AccountRecoverySession>(
            "SELECT * FROM account_recovery_sessions WHERE email = $1 AND completed = false AND expires_at > NOW()"
        )
        .bind(&email)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| AppError::NotFoundError("No active recovery session found".to_string()))?;

        // Verify the submitted code against the stored email OTP (Termii does not
        // verify email OTPs). No "default token" shortcut — Q-13 removed (§2.3).
        info!("Verifying email recovery OTP");
        let otp_id = sqlx::query_scalar::<_, Uuid>(
            "SELECT id FROM otps WHERE phone_number = $1 AND otp_code = $2 AND otp_type = 'email_recovery' AND verified = false AND expires_at > NOW()"
        )
        .bind(&email)
        .bind(&otp_code)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| AppError::OtpError("Invalid or expired OTP".to_string()))?;

        // Mark OTP as verified
        sqlx::query!("UPDATE otps SET verified = true WHERE id = $1", otp_id)
            .execute(&self.db)
            .await?;

        // Update recovery session
        recovery_session.email_otp_verified = true;
        sqlx::query!(
            "UPDATE account_recovery_sessions SET email_otp_verified = true, updated_at = NOW() WHERE id = $1",
            recovery_session.id
        )
        .execute(&self.db)
        .await?;

        Ok(AccountRecoveryResponse {
            message: "Email OTP verified successfully. You can now provide a new phone number"
                .to_string(),
            recovery_session_id: Some(recovery_session.id.to_string()),
            pin_id: None,
        })
    }

    pub async fn update_phone_number_for_recovery(
        &self,
        recovery_session_id: String,
        new_phone_number: String,
    ) -> Result<AccountRecoveryResponse, AppError> {
        // Validate phone number
        Self::validate_phone_number(&new_phone_number)?;

        // Parse recovery session ID
        let session_uuid = Uuid::parse_str(&recovery_session_id)
            .map_err(|_| AppError::ValidationError("Invalid recovery session ID".to_string()))?;

        // Find and validate recovery session
        let recovery_session = sqlx::query_as::<_, AccountRecoverySession>(
            "SELECT * FROM account_recovery_sessions WHERE id = $1 AND completed = false AND expires_at > NOW() AND email_otp_verified = true"
        )
        .bind(session_uuid)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Invalid or expired recovery session".to_string()))?;

        // Check if phone number is already in use by another user
        let existing_user = sqlx::query!(
            "SELECT id FROM users WHERE phone_number = $1 AND id != $2",
            &new_phone_number,
            recovery_session.user_id
        )
        .fetch_optional(&self.db)
        .await?;

        if existing_user.is_some() {
            return Err(AppError::ValidationError(
                "This phone number is already registered to another account".to_string(),
            ));
        }

        // Send OTP to new phone number with fallback
        let (pin_id, otp_code) = match self.send_otp_via_termii_in_app(&new_phone_number).await {
            Ok(res) => res,
            Err(e) => {
                // Fail closed: never fall back to a fixed "123456" code (§2.3).
                log::error!("[AuthService] Account recovery OTP delivery failed: {}", e);
                return Err(AppError::OtpError(
                    "Could not send the verification code. Please try again.".to_string(),
                ));
            }
        };

        // Update recovery session with new phone number and pin_id
        sqlx::query!(
            "UPDATE account_recovery_sessions SET new_phone_number = $1, pin_id = $2, updated_at = NOW() WHERE id = $3",
            &new_phone_number,
            &pin_id,
            session_uuid
        )
        .execute(&self.db)
        .await?;

        // Save OTP to database
        self.save_otp_with_pin_id(
            Some(recovery_session.user_id),
            None,
            &new_phone_number,
            &otp_code,
            &pin_id,
            "phone_recovery",
            Utc::now() + Duration::minutes(self.config.auth.otp_expiry_minutes as i64),
        )
        .await?;

        Ok(AccountRecoveryResponse {
            message: "OTP sent to your new phone number".to_string(),
            recovery_session_id: Some(recovery_session_id),
            pin_id: Some(pin_id),
        })
    }

    pub async fn verify_new_phone_otp(
        &self,
        recovery_session_id: String,
        otp_code: String,
        pin_id: String,
    ) -> Result<AccountRecoveryResponse, AppError> {
        // Parse recovery session ID
        let session_uuid = Uuid::parse_str(&recovery_session_id)
            .map_err(|_| AppError::ValidationError("Invalid recovery session ID".to_string()))?;

        // Find and validate recovery session
        let recovery_session = sqlx::query_as::<_, AccountRecoverySession>(
            "SELECT * FROM account_recovery_sessions WHERE id = $1 AND completed = false AND expires_at > NOW() AND email_otp_verified = true AND new_phone_number IS NOT NULL"
        )
        .bind(session_uuid)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Invalid or expired recovery session".to_string()))?;

        // Verify OTP with Termii
        self.verify_otp_via_termii(&pin_id, &otp_code).await?;

        // Mark OTP as verified in database
        let uuid_pin_id = Uuid::parse_str(&pin_id)
            .map_err(|_| AppError::OtpError("Invalid pin_id".to_string()))?;

        sqlx::query!("UPDATE otps SET verified = true WHERE id = $1", uuid_pin_id)
            .execute(&self.db)
            .await?;

        // Update recovery session
        sqlx::query!(
            "UPDATE account_recovery_sessions SET phone_otp_verified = true, updated_at = NOW() WHERE id = $1",
            session_uuid
        )
        .execute(&self.db)
        .await?;

        Ok(AccountRecoveryResponse {
            message: "Phone number verified successfully. You can now set a new transaction PIN"
                .to_string(),
            recovery_session_id: Some(recovery_session_id),
            pin_id: None,
        })
    }

    pub async fn complete_account_recovery(
        &self,
        recovery_session_id: String,
        new_transaction_pin: String,
    ) -> Result<CompleteAccountRecoveryResponse, AppError> {
        // Validate PIN
        let (is_valid, err) =
            crate::utils::validation::validate_transaction_pin(&new_transaction_pin);
        if !is_valid || new_transaction_pin.len() != 6 {
            return Err(AppError::ValidationError(
                err.unwrap_or("PIN must be exactly 6 digits".to_string()),
            ));
        }

        // Parse recovery session ID
        let session_uuid = Uuid::parse_str(&recovery_session_id)
            .map_err(|_| AppError::ValidationError("Invalid recovery session ID".to_string()))?;

        // Find and validate recovery session
        let recovery_session = sqlx::query_as::<_, AccountRecoverySession>(
            "SELECT * FROM account_recovery_sessions WHERE id = $1 AND completed = false AND expires_at > NOW() AND email_otp_verified = true AND phone_otp_verified = true"
        )
        .bind(session_uuid)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| AppError::NotFoundError("Invalid or incomplete recovery session".to_string()))?;

        // Hash the new PIN
        let salt = SaltString::generate(&mut OsRng);
        let argon2 = Argon2::default();
        let pin_hash = argon2
            .hash_password(new_transaction_pin.as_bytes(), &salt)
            .map_err(|_| AppError::InternalServerError("Failed to hash PIN".to_string()))?
            .to_string();

        // Update user with new phone number and PIN
        let new_phone_number = recovery_session.new_phone_number.as_ref().ok_or_else(|| {
            AppError::InternalServerError(
                "New phone number not set in recovery session".to_string(),
            )
        })?;

        let updated_user = sqlx::query_as::<_, User>(
            "UPDATE users SET phone_number = $1, phone_verified = true, transaction_pin_hash = $2, updated_at = NOW() WHERE id = $3 RETURNING *"
        )
        .bind(new_phone_number)
        .bind(pin_hash)
        .bind(recovery_session.user_id)
        .fetch_one(&self.db)
        .await?;

        // Mark recovery session as completed
        sqlx::query!(
            "UPDATE account_recovery_sessions SET completed = true, updated_at = NOW() WHERE id = $1",
            session_uuid
        )
        .execute(&self.db)
        .await?;

        // Create UserDto with store information
        let user_dto = UserDto::from_user_with_store(updated_user, &self.db)
            .await
            .map_err(|e| AppError::DatabaseError(format!("Failed to fetch user store: {}", e)))?;

        // Generate JWT token
        let jwt_service = JwtService::new(
            self.config.auth.jwt_secret.clone(),
            self.config.auth.session_duration_hours,
        );
        let token = jwt_service.generate_user_token(recovery_session.user_id)?;

        Ok(CompleteAccountRecoveryResponse {
            message: "Account recovery completed successfully. You can now login with your new phone number and PIN".to_string(),
            user: user_dto,
            token,
        })
    }

    pub async fn send_email_verification(&self, email: String) -> Result<OtpResponse, AppError> {
        // Basic email validation
        if !email.contains('@') || email.len() < 5 {
            return Err(AppError::ValidationError(
                "Invalid email address".to_string(),
            ));
        }

        // Check if user with this email exists (required)
        let user =
            sqlx::query_as::<_, User>("SELECT * FROM users WHERE email = $1 AND status = 'active'")
                .bind(&email)
                .fetch_optional(&self.db)
                .await?
                .ok_or_else(|| {
                    AppError::NotFoundError("No user found with this email address".to_string())
                })?;

        // If email is already verified, return error
        if user.email_verified {
            return Err(AppError::ValidationError(
                "Email is already verified".to_string(),
            ));
        }

        // Generate OTP using default tokens (Development Mode)
        let otp_code = self.generate_otp();

        // Send OTP via email (Development Mode: commented Termii implementation)
        let pin_id = self.send_otp_via_termii_email(&email, &otp_code).await?;

        // Save OTP to database using phone_number column for email
        self.save_otp_with_pin_id(
            Some(user.id),
            None,
            &email,
            &otp_code,
            &pin_id,
            "email_verification",
            Utc::now() + Duration::minutes(self.config.auth.otp_expiry_minutes as i64),
        )
        .await?;

        info!("Email verification OTP sent to: {}", email);

        Ok(OtpResponse {
            message: "Verification code sent to your email".to_string(),
            expires_at: Utc::now() + Duration::minutes(self.config.auth.otp_expiry_minutes as i64),
            pin_id: Some(pin_id),
        })
    }

    pub async fn verify_email(
        &self,
        email: String,
        otp_code: String,
    ) -> Result<crate::models::auth::user::EmailVerificationResponse, AppError> {
        // Basic email validation
        if !email.contains('@') || email.len() < 5 {
            return Err(AppError::ValidationError(
                "Invalid email address".to_string(),
            ));
        }

        // Verify the submitted code against the stored email OTP (Termii does not
        // verify email OTPs). No "default token" shortcut — Q-13 removed (§2.3).
        info!("Verifying email verification OTP");
        let otp_id = sqlx::query_scalar::<_, Uuid>(
            "SELECT id FROM otps WHERE phone_number = $1 AND otp_code = $2 AND otp_type = 'email_verification' AND verified = false AND expires_at > NOW()"
        )
        .bind(&email)
        .bind(&otp_code)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| AppError::OtpError("Invalid or expired OTP".to_string()))?;

        // Mark OTP as verified
        sqlx::query!("UPDATE otps SET verified = true WHERE id = $1", otp_id)
            .execute(&self.db)
            .await?;

        // Find user with this email
        let user =
            sqlx::query_as::<_, User>("SELECT * FROM users WHERE email = $1 AND status = 'active'")
                .bind(&email)
                .fetch_optional(&self.db)
                .await?
                .ok_or_else(|| {
                    AppError::NotFoundError("No user found with this email address".to_string())
                })?;

        let user_dto = if user.email_verified {
            // Email is already verified, just return the user data
            info!("Email already verified for user_id: {}", user.id);
            crate::models::auth::user::UserDto::from(user)
        } else {
            // Update user email_verified status
            sqlx::query!(
                "UPDATE users SET email_verified = true, updated_at = NOW() WHERE id = $1",
                user.id
            )
            .execute(&self.db)
            .await?;

            // Fetch the updated user
            let updated_user = sqlx::query_as::<_, User>("SELECT * FROM users WHERE id = $1")
                .bind(user.id)
                .fetch_one(&self.db)
                .await?;

            info!("Email verified successfully for user_id: {}", user.id);
            crate::models::auth::user::UserDto::from(updated_user)
        };

        Ok(crate::models::auth::user::EmailVerificationResponse {
            message: "Email verified successfully".to_string(),
            email_verified: true,
            user: Some(user_dto),
        })
    }

    /// Store phone hash for contact matching
    /// This is called after phone verification to enable contact matching
    /// Stores in both database and Bloom filter for fast lookups
    async fn store_phone_hash_for_contact_matching(
        &self,
        user_id: Uuid,
        phone_number: &str,
    ) -> Result<(), AppError> {
        // Normalize and hash phone number
        let (hash, normalized) = PhoneNormalizationService::normalize_and_hash(phone_number)?;

        // Store in database
        sqlx::query(
            r#"
            INSERT INTO user_phone_hashes (user_id, phone_hash, phone_normalized)
            VALUES ($1, $2, $3)
            ON CONFLICT (user_id, phone_hash) DO NOTHING
            "#,
        )
        .bind(user_id)
        .bind(&hash)
        .bind(&normalized)
        .execute(&self.db)
        .await?;

        // Add to Bloom filter for fast contact matching
        // This is critical - without it, contacts won't be found even if they're in the database
        let redis_client = redis::Client::open(self.config.redis.url.as_str())
            .map_err(|e| AppError::RedisError(format!("Failed to create Redis client: {}", e)))?;
        let bloom_filter = BloomFilterService::new(redis_client);

        if let Err(e) = bloom_filter.add(&hash).await {
            warn!(
                "Failed to add phone hash to Bloom filter for user_id {}: {}",
                user_id, e
            );
            // Don't fail the whole operation if Bloom filter fails, but log it
        } else {
            info!("Added phone hash to Bloom filter for user_id: {}", user_id);
        }

        info!(
            "Stored phone hash for contact matching for user_id: {}",
            user_id
        );
        Ok(())
    }
}

#[cfg(test)]
mod q13_generation_tests {
    use super::AuthService;

    /// The OTP generator must produce a real random 6-digit code — never a
    /// guessable "default token". Range 100000..=999999 is always six digits
 /// and excludes 000000.
    #[test]
    fn generate_numeric_otp_is_real_six_digits() {
        for _ in 0..5_000 {
            let otp = AuthService::generate_numeric_otp();
            assert_eq!(otp.len(), 6, "OTP must be 6 chars, got {otp:?}");
            assert!(
                otp.chars().all(|c| c.is_ascii_digit()),
                "OTP must be all digits, got {otp:?}"
            );
            let n: u32 = otp.parse().expect("OTP parses as u32");
            assert!((100_000..=999_999).contains(&n), "OTP out of range: {n}");
        }
    }
}

#[cfg(test)]
mod phone_validation_tests {
    use super::AuthService;

    /// Pinning existing, previously-untested behavior before a second caller
    /// (offline-contact-calling's dial-path validation) starts depending on
    /// it — see CLAUDE.md §10, "existing code has no tests, add tests for it".
    #[test]
    fn accepts_a_well_formed_nigerian_mobile_number() {
        assert!(AuthService::validate_phone_number("+234 801 234 5678").is_ok());
        assert!(AuthService::validate_phone_number("2348012345678").is_ok());
    }

    #[test]
    fn rejects_non_digit_characters() {
        assert!(AuthService::validate_phone_number("234-801-abcd-5678").is_err());
    }

    #[test]
    fn rejects_too_short() {
        assert!(AuthService::validate_phone_number("12345").is_err());
    }

    #[test]
    fn rejects_too_long() {
        assert!(AuthService::validate_phone_number("1234567890123456").is_err());
    }

    #[test]
    fn rejects_a_234_number_with_the_wrong_length() {
        assert!(AuthService::validate_phone_number("234801234567").is_err());
    }

    #[test]
    fn rejects_a_234_number_with_a_non_mobile_prefix() {
        // Valid Nigerian mobile numbers start with 7, 8, or 9 after the 234
        // country code; 2 is not a mobile prefix.
        assert!(AuthService::validate_phone_number("2342012345678").is_err());
    }
}

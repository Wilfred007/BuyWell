// use crate::config::Config;
// use crate::errors::AppError;
// use chrono::Utc;
// use jsonwebtoken::{Algorithm, EncodingKey, Header};
// use serde::{Deserialize, Serialize};
// use std::fs;
// use std::time::Duration;

// // JWT claims for APNs authentication
// #[derive(Debug, Serialize)]
// struct ApnsJwtClaims {
//     iss: String, // Team ID
//     iat: i64,    // Issued at
// }

// // APNs notification payload structure
// #[derive(Debug, Serialize)]
// struct ApnsPayload {
//     aps: ApnsAps,
//     #[serde(flatten)]
//     custom_data: serde_json::Value,
// }

// #[derive(Debug, Serialize)]
// struct ApnsAps {
//     #[serde(skip_serializing_if = "Option::is_none")]
//     alert: Option<ApnsAlert>,
//     #[serde(skip_serializing_if = "Option::is_none")]
//     sound: Option<String>,
//     #[serde(rename = "content-available")]
//     #[serde(skip_serializing_if = "Option::is_none")]
//     content_available: Option<u8>,
// }

// #[derive(Debug, Serialize)]
// struct ApnsAlert {
//     title: String,
//     body: String,
// }

// // APNs response
// #[derive(Debug, Deserialize)]
// struct ApnsResponse {
//     #[serde(skip_serializing_if = "Option::is_none")]
//     reason: Option<String>,
// }

// pub struct ApnsService {
//     config: ApnsConfig,
//     private_key: String,
//     http_client: reqwest::Client,
// }

// #[derive(Debug, Clone)]
// struct ApnsConfig {
//     key_id: String,
//     team_id: String,
//     bundle_id: String,
//     voip_key_path: String,
// }

// impl ApnsService {
//     pub fn new(config: &Config) -> Result<Self, AppError> {
//         // Check if APNS config is available
//         let key_id = config.apns.key_id.as_ref().ok_or_else(|| {
//             AppError::ConfigurationError("APNS_KEY_ID must be set to use APNS service".to_string())
//         })?;
//         let team_id = config.apns.team_id.as_ref().ok_or_else(|| {
//             AppError::ConfigurationError("APNS_TEAM_ID must be set to use APNS service".to_string())
//         })?;
//         let bundle_id = config.apns.bundle_id.as_ref().ok_or_else(|| {
//             AppError::ConfigurationError(
//                 "APNS_BUNDLE_ID must be set to use APNS service".to_string(),
//             )
//         })?;
//         // Load the .p8 private key — prefer APNS_VOIP_PRIVATE_KEY env var (cloud-friendly),
//         // fall back to reading from the file path (local/on-disk deployments).
//         let voip_key_path = config.apns.voip_key_path.as_deref().unwrap_or("config/apns_voip_key.p8");

//         let private_key = if let Some(ref key_contents) = config.apns.voip_private_key {
//             if key_contents.trim().is_empty() {
//                 return Err(AppError::ConfigurationError(
//                     "APNS_VOIP_PRIVATE_KEY is set but empty".to_string(),
//                 ));
//             }
//             // Env vars sometimes have literal \n instead of real newlines — normalize them
//             key_contents.replace("\\n", "\n")
//         } else {
//             // Fall back to reading from file
//             fs::read_to_string(voip_key_path).map_err(|e| {
//                 AppError::ConfigurationError(format!(
//                     "Failed to read APNs VoIP key file from '{}': {}. \
//                      Alternatively set APNS_VOIP_PRIVATE_KEY env var with the key contents.",
//                     voip_key_path, e
//                 ))
//             })?
//         };

//         let apns_config = ApnsConfig {
//             key_id: key_id.clone(),
//             team_id: team_id.clone(),
//             bundle_id: bundle_id.clone(),
//             voip_key_path: voip_key_path.to_string(),
//         };

//         // Create reusable HTTP/2 client with connection pooling
//         // This client will be reused for all APNs requests
//         let http_client = reqwest::Client::builder()
//             .timeout(Duration::from_secs(10))
//             .http2_prior_knowledge() // APNs requires HTTP/2
//             .pool_idle_timeout(Duration::from_secs(90)) // Keep connections alive for 90s
//             .pool_max_idle_per_host(10) // Allow up to 10 idle connections per host
//             .build()
//             .map_err(|e| {
//                 AppError::ConfigurationError(format!("Failed to create HTTP client: {}", e))
//             })?;

//         Ok(Self {
//             config: apns_config,
//             private_key,
//             http_client,
//         })
//     }

//     /// Generate JWT token for APNs authentication
//     fn generate_jwt_token(&self) -> Result<String, AppError> {
//         let now = Utc::now();
//         let claims = ApnsJwtClaims {
//             iss: self.config.team_id.clone(),
//             iat: now.timestamp(),
//         };

//         // Create header with Key ID
//         let mut header = Header::new(Algorithm::ES256);
//         header.kid = Some(self.config.key_id.clone());

//         // Parse the private key (remove newlines if present)
//         let private_key = self.private_key.replace("\\n", "\n");

//         // Create encoding key from PEM
//         // Apple .p8 keys are typically PKCS#8 format containing EC keys
//         // jsonwebtoken's from_ec_pem should handle most Apple .p8 keys
//         // If this fails, the key might need to be converted to SEC1 format
//         let encoding_key = EncodingKey::from_ec_pem(private_key.as_bytes())
//             .map_err(|e| {
//                 AppError::ConfigurationError(format!(
//                     "Failed to parse APNs private key. Error: {}. \
//                     Note: If your .p8 key is in PKCS#8 format, you may need to convert it to SEC1 format \
//                     (BEGIN EC PRIVATE KEY) for ES256 algorithm.",
//                     e
//                 ))
//             })?;

//         // Encode JWT
//         let token = jsonwebtoken::encode(&header, &claims, &encoding_key).map_err(|e| {
//             AppError::InternalServerError(format!("Failed to generate APNs JWT: {}", e))
//         })?;

//         Ok(token)
//     }

//     /// Send VoIP push notification to iOS device
//     pub async fn send_voip_push(
//         &self,
//         voip_token: &str,
//         caller_name: &str,
//         channel_id: &str,
//         call_type: &str,
//         caller_id: &str,
//         caller_name_opt: Option<&str>,
//         caller_full_name_opt: Option<&str>,
//         caller_profile_image_url_opt: Option<&str>,
//         call_request_opt: Option<&str>,
//         call_uuid_opt: Option<&str>,
//         call_ui_type: &str,
//         intent_type: Option<&str>,
//         request_description: Option<&str>,
//         urgency_level: Option<&str>,
//         is_one_time: Option<bool>,
//         location_type: Option<&str>,
//         frequency_type: Option<&str>,
//         call_request_images: Option<&Vec<String>>,
//         accept_deep_link: Option<&str>,
//         end_deep_link: Option<&str>,
//         default_deep_link: Option<&str>,
//         livekit_token: Option<&str>,
//     ) -> Result<(), AppError> {
//         if voip_token.is_empty() {
//             return Err(AppError::ValidationError(
//                 "VoIP token cannot be empty".to_string(),
//             ));
//         }

//         // Generate JWT token for authentication
//         let jwt_token = self.generate_jwt_token()?;

//         // Build the topic (bundle ID + ".voip")
//         let topic = format!("{}.voip", self.config.bundle_id);

//         // Build custom data payload with all required fields
//         let mut custom_data = serde_json::json!({
//             "type": "INCOMING_CALL",
//             "channel_id": channel_id,
//             "caller_name": caller_name,
//             "call_type": call_type,
//             "caller_id": caller_id,
//             "call_ui_type": call_ui_type,
//         });

//         // Add optional fields
//         if let Some(name) = caller_name_opt {
//             custom_data["caller_name"] = serde_json::json!(name);
//         }
//         if let Some(full_name) = caller_full_name_opt {
//             custom_data["caller_full_name"] = serde_json::json!(full_name);
//         }
//         if let Some(profile_url) = caller_profile_image_url_opt {
//             custom_data["caller_profile_image_url"] = serde_json::json!(profile_url);
//         }
//         if let Some(request) = call_request_opt {
//             custom_data["call_request"] = serde_json::json!(request);
//         }
//         if let Some(uuid) = call_uuid_opt {
//             custom_data["call_uuid"] = serde_json::json!(uuid);
//         }
//         if let Some(val) = intent_type {
//             custom_data["intent_type"] = serde_json::json!(val);
//         }
//         if let Some(val) = request_description {
//             custom_data["request_description"] = serde_json::json!(val);
//         }
//         if let Some(val) = urgency_level {
//             custom_data["urgency_level"] = serde_json::json!(val);
//         }
//         if let Some(val) = is_one_time {
//             custom_data["is_one_time"] = serde_json::json!(val);
//         }
//         if let Some(val) = location_type {
//             custom_data["location_type"] = serde_json::json!(val);
//         }
//         if let Some(val) = frequency_type {
//             custom_data["frequency_type"] = serde_json::json!(val);
//         }
//         if let Some(val) = call_request_images {
//             custom_data["call_request_images"] = serde_json::json!(val);
//         }
//         if let Some(accept_link) = accept_deep_link {
//             custom_data["accept_deep_link"] = serde_json::json!(accept_link);
//         }
//         if let Some(end_link) = end_deep_link {
//             custom_data["end_deep_link"] = serde_json::json!(end_link);
//         }
//         if let Some(default_link) = default_deep_link {
//             custom_data["default_deep_link"] = serde_json::json!(default_link);
//         }
//         if let Some(token) = livekit_token {
//             custom_data["token"] = serde_json::json!(token);
//         }

//         // Build APNs payload.
//         // IMPORTANT: A true VoIP push must NOT have aps.alert or aps.sound.
//         // Including alert/sound makes Apple treat it as a regular notification push,
//         // which means PushKit never fires and CallKit never shows the native call UI.
//         // The aps block must only contain content-available: 1.
//         // All call data goes in the top-level custom fields (flattened alongside aps).
//         let payload = ApnsPayload {
//             aps: ApnsAps {
//                 alert: None,             // ← must be absent for VoIP push
//                 sound: None,             // ← must be absent for VoIP push
//                 content_available: Some(1),
//             },
//             custom_data,
//         };

//         // Serialize payload
//         let payload_json = serde_json::to_string(&payload).map_err(|e| {
//             AppError::InternalServerError(format!("Failed to serialize payload: {}", e))
//         })?;

//         // Log the actual payload being sent (debug level)
//         log::debug!(
//             "APNs VoIP payload being sent to device token {}...: {}",
//             if voip_token.len() > 20 {
//                 &voip_token[..20]
//             } else {
//                 voip_token
//             },
//             payload_json
//         );

//         // Build APNs URL (use sandbox for development, production for release)
//         // Default to sandbox if not specified
//         let apns_server = std::env::var("APNS_ENVIRONMENT")
//             .unwrap_or_else(|_| "sandbox".to_string());
        
//         let base_url = if apns_server == "production" {
//             "https://api.push.apple.com"
//         } else {
//             "https://api.development.push.apple.com"
//         };
        
//         let url = format!("{}/3/device/{}", base_url, voip_token);

//         log::info!(
//             "Sending VoIP push to device token (first 20 chars): {}..., topic: {}",
//             if voip_token.len() > 20 {
//                 &voip_token[..20]
//             } else {
//                 voip_token
//             },
//             topic
//         );

//         // Send request to APNs using the reusable HTTP/2 client
//         let response = self.http_client
//             .post(&url)
//             .header("Authorization", format!("Bearer {}", jwt_token))
//             .header("apns-topic", &topic)
//             .header("apns-push-type", "voip")
//             .header("apns-priority", "10")
//             .header("Content-Type", "application/json")
//             .body(payload_json)
//             .send()
//             .await
//             .map_err(|e| AppError::InternalServerError(format!("APNs request failed: {}", e)))?;

//         let status = response.status();
//         let response_text = response.text().await.unwrap_or_default();

//         if !status.is_success() {
//             log::error!("APNs error: {} - {}", status, response_text);

//             // Try to parse error reason
//             let error_msg =
//                 if let Ok(apns_error) = serde_json::from_str::<ApnsResponse>(&response_text) {
//                     if let Some(reason) = apns_error.reason {
//                         format!("APNs error ({}): {}", status, reason)
//                     } else {
//                         format!("APNs error: {} - {}", status, response_text)
//                     }
//                 } else {
//                     format!("APNs error: {} - {}", status, response_text)
//                 };

//             return Err(AppError::InternalServerError(error_msg));
//         }

//         log::info!(
//             "VoIP push sent successfully to device token (first 20 chars): {}...",
//             if voip_token.len() > 20 {
//                 &voip_token[..20]
//             } else {
//                 voip_token
//             }
//         );

//         Ok(())
//     }

//     /// Send a silent background push notification (for cart sync, etc.)
//     /// Uses priority 5, background push type, and content-available flag
//     pub async fn send_silent_background_push(
//         &self,
//         device_token: &str,
//         data: serde_json::Value,
//     ) -> Result<(), AppError> {
//         log::info!(
//             "[APNs] Sending silent background push to device token: {}...",
//             if device_token.len() > 8 {
//                 &device_token[..8]
//             } else {
//                 device_token
//             }
//         );

//         // Generate JWT token
//         let jwt_token = self.generate_jwt_token()?;

//         // Build topic (bundle ID for background pushes)
//         let topic = &self.config.bundle_id;

//         // Build APNs payload for silent background push
//         // No alert, no sound, no badge - just content-available and custom data
//         let payload = ApnsPayload {
//             aps: ApnsAps {
//                 alert: None,
//                 sound: None,
//                 content_available: Some(1),
//             },
//             custom_data: data,
//         };

//         // Serialize payload
//         let payload_json = serde_json::to_string(&payload).map_err(|e| {
//             AppError::InternalServerError(format!("Failed to serialize payload: {}", e))
//         })?;

//         log::debug!("[APNs] Silent push payload: {}", payload_json);

//         // Build APNs URL
//         let apns_server = std::env::var("APNS_ENVIRONMENT")
//             .unwrap_or_else(|_| "sandbox".to_string());
        
//         let base_url = if apns_server == "production" {
//             "https://api.push.apple.com"
//         } else {
//             "https://api.development.push.apple.com"
//         };
        
//         let url = format!("{}/3/device/{}", base_url, device_token);

//         // Send request to APNs with background priority using reusable client
//         let response = self.http_client
//             .post(&url)
//             .header("Authorization", format!("Bearer {}", jwt_token))
//             .header("apns-topic", topic)
//             .header("apns-push-type", "background")  // background type
//             .header("apns-priority", "5")            // priority 5 for background
//             .header("Content-Type", "application/json")
//             .body(payload_json)
//             .send()
//             .await
//             .map_err(|e| AppError::InternalServerError(format!("APNs request failed: {}", e)))?;

//         let status = response.status();
//         let response_text = response.text().await.unwrap_or_default();

//         if !status.is_success() {
//             log::error!("[APNs] Silent push error: {} - {}", status, response_text);

//             let error_msg =
//                 if let Ok(apns_error) = serde_json::from_str::<ApnsResponse>(&response_text) {
//                     if let Some(reason) = apns_error.reason {
//                         format!("APNs error ({}): {}", status, reason)
//                     } else {
//                         format!("APNs error: {} - {}", status, response_text)
//                     }
//                 } else {
//                     format!("APNs error: {} - {}", status, response_text)
//                 };

//             return Err(AppError::InternalServerError(error_msg));
//         }

//         log::info!(
//             "[APNs] ✅ Silent background push sent successfully to device token: {}...",
//             if device_token.len() > 8 {
//                 &device_token[..8]
//             } else {
//                 device_token
//             }
//         );

//         Ok(())
//     }
// }


use crate::config::Config;
use crate::errors::AppError;
use base64::Engine;
use chrono::Utc;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use serde::{Deserialize, Serialize};
use std::fs;
use std::sync::Mutex;
use std::time::Duration;

// JWT claims for APNs authentication
#[derive(Debug, Serialize)]
struct ApnsJwtClaims {
    iss: String, // Team ID
    iat: i64,    // Issued at
}

// APNs notification payload structure
#[derive(Debug, Serialize)]
struct ApnsPayload {
    aps: ApnsAps,
    #[serde(flatten)]
    custom_data: serde_json::Value,
}

#[derive(Debug, Serialize)]
struct ApnsAps {
    #[serde(skip_serializing_if = "Option::is_none")]
    alert: Option<ApnsAlert>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sound: Option<String>,
    #[serde(rename = "content-available")]
    #[serde(skip_serializing_if = "Option::is_none")]
    content_available: Option<u8>,
}

#[derive(Debug, Serialize)]
struct ApnsAlert {
    title: String,
    body: String,
}

// APNs error response — Deserialize only, so skip_serializing_if is not applicable here
#[derive(Debug, Deserialize)]
struct ApnsResponse {
    reason: Option<String>,
}

// Cached JWT with the timestamp it was issued at
struct CachedJwt {
    token: String,
    issued_at: i64, // Unix timestamp (seconds)
}

const APNS_SANDBOX_URL: &str = "https://api.development.push.apple.com";
const APNS_PRODUCTION_URL: &str = "https://api.push.apple.com";

pub struct ApnsService {
    config: ApnsConfig,
    private_key_der: Vec<u8>,
    http_client: reqwest::Client,
    cached_jwt: Mutex<Option<CachedJwt>>,
}

#[derive(Debug, Clone)]
struct ApnsConfig {
    key_id: String,
    team_id: String,
    bundle_id: String,
    // FIX: voip_key_path removed — the private key is loaded into memory at
    // construction time and stored in `private_key`. Keeping the path around
    // afterwards served no purpose and was misleading.
}

impl ApnsService {
    pub fn new(config: &Config) -> Result<Self, AppError> {
        let key_id = config.apns.key_id.as_ref().ok_or_else(|| {
            AppError::ConfigurationError("APNS_KEY_ID must be set to use APNS service".to_string())
        })?;
        let team_id = config.apns.team_id.as_ref().ok_or_else(|| {
            AppError::ConfigurationError(
                "APNS_TEAM_ID must be set to use APNS service".to_string(),
            )
        })?;
        let bundle_id = config.apns.bundle_id.as_ref().ok_or_else(|| {
            AppError::ConfigurationError(
                "APNS_BUNDLE_ID must be set to use APNS service".to_string(),
            )
        })?;

        // Load the .p8 private key — prefer APNS_VOIP_PRIVATE_KEY env var (cloud-friendly),
        // fall back to reading from the file path (local/on-disk deployments).
        let voip_key_path = config
            .apns
            .voip_key_path
            .as_deref()
            .unwrap_or("config/apns_voip_key.p8");

        let raw_key = if let Some(ref key_contents) = config.apns.voip_private_key {
            if key_contents.trim().is_empty() {
                return Err(AppError::ConfigurationError(
                    "APNS_VOIP_PRIVATE_KEY is set but empty".to_string(),
                ));
            }
            // Env vars sometimes have literal \n instead of real newlines — normalise once here.
            key_contents.replace("\\n", "\n")
        } else {
            fs::read_to_string(voip_key_path).map_err(|e| {
                AppError::ConfigurationError(format!(
                    "Failed to read APNs VoIP key file from '{}': {}. \
                     Alternatively set APNS_VOIP_PRIVATE_KEY env var with the key contents.",
                    voip_key_path, e
                ))
            })?
        };

        // Extract raw DER bytes from the PEM.
        // jsonwebtoken 8.x's from_ec_der passes bytes directly to ring's from_pkcs8,
        // which accepts PKCS#8 DER — so we skip any SEC1 conversion and just strip headers.
        let private_key_der = Self::extract_pkcs8_der(&raw_key)?;

        let apns_config = ApnsConfig {
            key_id: key_id.clone(),
            team_id: team_id.clone(),
            bundle_id: bundle_id.clone(),
        };

        let http_client = reqwest::Client::builder()
            .timeout(Duration::from_secs(10))
            .http2_prior_knowledge()
            .pool_idle_timeout(Duration::from_secs(90))
            .pool_max_idle_per_host(10)
            .build()
            .map_err(|e| {
                AppError::ConfigurationError(format!("Failed to create HTTP client: {}", e))
            })?;

        Ok(Self {
            config: apns_config,
            private_key_der,
            http_client,
            cached_jwt: Mutex::new(None),
        })
    }

    /// Return a valid JWT for APNs authentication, generating a new one only
    /// when the cached token is absent or older than 50 minutes.
    ///
    /// APNs tokens are valid for 60 minutes; the 50-minute threshold gives us a
    /// 10-minute safety margin before Apple starts rejecting requests with
    /// ExpiredProviderToken (403).
    fn get_or_refresh_jwt(&self) -> Result<String, AppError> {
        let now = Utc::now().timestamp();

        // Fast path — check the cache first (lock held only for the read).
        {
            let cache = self.cached_jwt.lock().unwrap();
            if let Some(ref cached) = *cache {
                // Refresh after 50 minutes (3 000 seconds).
                if now - cached.issued_at < 3_000 {
                    return Ok(cached.token.clone());
                }
            }
        }

        // Slow path — generate a fresh token and update the cache.
        let token = self.generate_jwt_token(now)?;

        let mut cache = self.cached_jwt.lock().unwrap();
        *cache = Some(CachedJwt {
            token: token.clone(),
            issued_at: now,
        });

        Ok(token)
    }

    /// Generate a fresh ES256 JWT for APNs authentication.
    ///
    /// `now` is passed in so the caller and cache share the same timestamp,
    /// avoiding a second `Utc::now()` call.
    fn generate_jwt_token(&self, now: i64) -> Result<String, AppError> {
        let claims = ApnsJwtClaims {
            iss: self.config.team_id.clone(),
            iat: now,
        };

        let mut header = Header::new(Algorithm::ES256);
        header.kid = Some(self.config.key_id.clone());

        // from_ec_der stores raw bytes passed directly to ring's from_pkcs8 — PKCS#8 DER works.
        let encoding_key = EncodingKey::from_ec_der(&self.private_key_der);

        let token = jsonwebtoken::encode(&header, &claims, &encoding_key).map_err(|e| {
            AppError::InternalServerError(format!("Failed to generate APNs JWT: {}", e))
        })?;

        Ok(token)
    }

    /// Strip PEM headers and return the raw DER bytes from an EC private key PEM.
    ///
    /// Apple ships .p8 AuthKeys in PKCS#8 ("BEGIN PRIVATE KEY"). We store the
    /// raw PKCS#8 DER and use `EncodingKey::from_ec_der` which passes bytes
    /// directly to ring's `EcdsaKeyPair::from_pkcs8` — no SEC1 conversion needed.
    ///
    /// Handles all env-var formats: proper multi-line, literal `\n` separators
    /// (already converted before this call), and space-separated single-line.
    fn extract_pkcs8_der(pem: &str) -> Result<Vec<u8>, AppError> {
        let pem_trimmed = pem.trim();

        let b64: String = if pem_trimmed.contains("BEGIN PRIVATE KEY") {
            pem_trimmed
                .replace("-----BEGIN PRIVATE KEY-----", "")
                .replace("-----END PRIVATE KEY-----", "")
                .split_whitespace()
                .collect()
        } else if pem_trimmed.contains("BEGIN EC PRIVATE KEY") {
            // SEC1 format — strip its headers; ring will accept the DER via from_ec_der
            pem_trimmed
                .replace("-----BEGIN EC PRIVATE KEY-----", "")
                .replace("-----END EC PRIVATE KEY-----", "")
                .split_whitespace()
                .collect()
        } else {
            return Err(AppError::ConfigurationError(
                "APNs private key must be PEM format with BEGIN PRIVATE KEY or BEGIN EC PRIVATE KEY header".to_string(),
            ));
        };

        if b64.is_empty() {
            return Err(AppError::ConfigurationError(
                "APNS_VOIP_PRIVATE_KEY PEM body is empty after stripping headers".to_string(),
            ));
        }

        base64::engine::general_purpose::STANDARD
            .decode(&b64)
            .map_err(|e| AppError::ConfigurationError(format!("Invalid APNs key PEM base64: {}", e)))
    }

    /// Validate that `token` looks like a real VoIP device token.
    /// APNs VoIP tokens are always exactly 64 lowercase hex characters.
    fn validate_voip_token(token: &str) -> Result<(), AppError> {
        if token.len() != 64 || !token.chars().all(|c| c.is_ascii_hexdigit()) {
            return Err(AppError::ValidationError(format!(
                "Invalid VoIP token format: expected 64 hex characters, got {} characters. \
                 Check that the iOS app is sending the raw token bytes converted to hex, \
                 not a base64 or UUID-formatted value.",
                token.len()
            )));
        }
        Ok(())
    }

    /// Send VoIP push notification to an iOS device.
    ///
    /// The payload intentionally omits `aps.alert` and `aps.sound` — including
    /// either field causes Apple to treat the push as a regular notification,
    /// which means PushKit never fires and CallKit never shows the native call UI.
    pub async fn send_voip_push(
        &self,
        voip_token: &str,
        caller_name: &str,
        channel_id: &str,
        call_type: &str,
        caller_id: &str,
        caller_name_opt: Option<&str>,
        caller_full_name_opt: Option<&str>,
        caller_profile_image_url_opt: Option<&str>,
        call_request_opt: Option<&str>,
        call_uuid_opt: Option<&str>,
        call_ui_type: &str,
        intent_type: Option<&str>,
        request_description: Option<&str>,
        urgency_level: Option<&str>,
        is_one_time: Option<bool>,
        location_type: Option<&str>,
        frequency_type: Option<&str>,
        call_request_images: Option<&Vec<String>>,
        accept_deep_link: Option<&str>,
        end_deep_link: Option<&str>,
        default_deep_link: Option<&str>,
        livekit_token: Option<&str>,
        store_name: Option<&str>,
    ) -> Result<(), AppError> {
        // FIX: Validate token format before wasting a network round-trip.
        Self::validate_voip_token(voip_token)?;

        // FIX: Reuse cached JWT instead of regenerating on every call.
        let jwt_token = self.get_or_refresh_jwt()?;

        let topic = format!("{}.voip", self.config.bundle_id);

        let mut custom_data = serde_json::json!({
            "type": "INCOMING_CALL",
            "channel_id": channel_id,
            "caller_name": caller_name,
            "call_type": call_type,
            "caller_id": caller_id,
            "call_ui_type": call_ui_type,
        });

        if let Some(name) = caller_name_opt {
            custom_data["caller_name"] = serde_json::json!(name);
        }
        if let Some(full_name) = caller_full_name_opt {
            custom_data["caller_full_name"] = serde_json::json!(full_name);
        }
        if let Some(profile_url) = caller_profile_image_url_opt {
            custom_data["caller_profile_image_url"] = serde_json::json!(profile_url);
        }
        if let Some(request) = call_request_opt {
            custom_data["call_request"] = serde_json::json!(request);
        }
        if let Some(uuid) = call_uuid_opt {
            custom_data["call_uuid"] = serde_json::json!(uuid);
        }
        if let Some(val) = intent_type {
            custom_data["intent_type"] = serde_json::json!(val);
        }
        if let Some(val) = request_description {
            custom_data["request_description"] = serde_json::json!(val);
        }
        if let Some(val) = urgency_level {
            custom_data["urgency_level"] = serde_json::json!(val);
        }
        if let Some(val) = is_one_time {
            custom_data["is_one_time"] = serde_json::json!(val);
        }
        if let Some(val) = location_type {
            custom_data["location_type"] = serde_json::json!(val);
        }
        if let Some(val) = frequency_type {
            custom_data["frequency_type"] = serde_json::json!(val);
        }
        if let Some(val) = call_request_images {
            custom_data["call_request_images"] = serde_json::json!(val);
        }
        if let Some(accept_link) = accept_deep_link {
            custom_data["accept_deep_link"] = serde_json::json!(accept_link);
        }
        if let Some(end_link) = end_deep_link {
            custom_data["end_deep_link"] = serde_json::json!(end_link);
        }
        if let Some(default_link) = default_deep_link {
            custom_data["default_deep_link"] = serde_json::json!(default_link);
        }
        if let Some(token) = livekit_token {
            custom_data["token"] = serde_json::json!(token);
        }
        if let Some(name) = store_name {
            custom_data["store_name"] = serde_json::json!(name);
        }

        let payload = ApnsPayload {
            aps: ApnsAps {
                alert: None,            // must be absent for VoIP push
                sound: None,            // must be absent for VoIP push
                content_available: Some(1),
            },
            custom_data,
        };

        let payload_json = serde_json::to_string(&payload).map_err(|e| {
            AppError::InternalServerError(format!("Failed to serialize payload: {}", e))
        })?;

        log::debug!(
            "APNs VoIP payload → token {}...: {}",
            &voip_token[..20],
            payload_json
        );

        let expiration = (Utc::now().timestamp() + 30).to_string();

        log::info!(
            "Sending VoIP push → token {}..., topic: {}",
            &voip_token[..20],
            topic
        );

        // Try sandbox first; on BadDeviceToken fall back to production.
        // This handles both Xcode/simulator (sandbox) and TestFlight/App Store (production)
        // tokens without needing an APNS_ENVIRONMENT config variable.
        match self
            .send_apns_request(
                APNS_SANDBOX_URL,
                voip_token,
                &jwt_token,
                &topic,
                "voip",
                "10",
                &expiration,
                payload_json.clone(),
            )
            .await
        {
            Ok(()) => {
                log::info!(
                    "VoIP push sent successfully (sandbox) → token {}...",
                    &voip_token[..20]
                );
                return Ok(());
            }
            Err(ref reason)
                if reason == "BadDeviceToken" || reason == "TopicDisallowed" =>
            {
                log::info!(
                    "Sandbox rejected token ({}), retrying on production → token {}...",
                    reason,
                    &voip_token[..20]
                );
            }
            Err(reason) => {
                return Err(AppError::InternalServerError(format!(
                    "APNs error: {}",
                    reason
                )));
            }
        }

        self.send_apns_request(
            APNS_PRODUCTION_URL,
            voip_token,
            &jwt_token,
            &topic,
            "voip",
            "10",
            &expiration,
            payload_json,
        )
        .await
        .map_err(|reason| AppError::InternalServerError(format!("APNs error: {}", reason)))?;

        log::info!(
            "VoIP push sent successfully (production) → token {}...",
            &voip_token[..20]
        );
        Ok(())
    }

    /// Send a silent background push notification (for cart sync, etc.).
    /// Uses priority 5 and `apns-push-type: background` as required by Apple.
    pub async fn send_silent_background_push(
        &self,
        device_token: &str,
        data: serde_json::Value,
    ) -> Result<(), AppError> {
        if device_token.is_empty() {
            return Err(AppError::ValidationError(
                "Device token cannot be empty".to_string(),
            ));
        }

        log::info!(
            "[APNs] Sending silent background push → token {}...",
            &device_token[..device_token.len().min(8)]
        );

        // FIX: Reuse cached JWT.
        let jwt_token = self.get_or_refresh_jwt()?;

        let topic = &self.config.bundle_id;

        let payload = ApnsPayload {
            aps: ApnsAps {
                alert: None,
                sound: None,
                content_available: Some(1),
            },
            custom_data: data,
        };

        let payload_json = serde_json::to_string(&payload).map_err(|e| {
            AppError::InternalServerError(format!("Failed to serialize payload: {}", e))
        })?;

        log::debug!("[APNs] Silent push payload: {}", payload_json);

        let expiration = "0".to_string(); // background pushes don't need retry

        match self
            .send_apns_request(
                APNS_SANDBOX_URL,
                device_token,
                &jwt_token,
                topic,
                "background",
                "5",
                &expiration,
                payload_json.clone(),
            )
            .await
        {
            Ok(()) => {
                log::info!(
                    "[APNs] Silent push sent (sandbox) → token {}...",
                    &device_token[..device_token.len().min(8)]
                );
                return Ok(());
            }
            Err(ref reason)
                if reason == "BadDeviceToken" || reason == "TopicDisallowed" =>
            {
                log::info!(
                    "[APNs] Sandbox rejected silent push ({}), retrying on production",
                    reason
                );
            }
            Err(reason) => {
                return Err(AppError::InternalServerError(format!(
                    "APNs error: {}",
                    reason
                )));
            }
        }

        self.send_apns_request(
            APNS_PRODUCTION_URL,
            device_token,
            &jwt_token,
            topic,
            "background",
            "5",
            &expiration,
            payload_json,
        )
        .await
        .map_err(|reason| AppError::InternalServerError(format!("APNs error: {}", reason)))?;

        log::info!(
            "[APNs] Silent push sent (production) → token {}...",
            &device_token[..device_token.len().min(8)]
        );
        Ok(())
    }

    /// Execute a single APNs HTTP/2 request and return Ok(()) on success or
    /// Err(reason_string) on failure. The reason string is the `reason` field
    /// from Apple's JSON error body (e.g. "BadDeviceToken"), or a generic
    /// description for network/parse errors.
    async fn send_apns_request(
        &self,
        base_url: &str,
        device_token: &str,
        jwt_token: &str,
        topic: &str,
        push_type: &str,
        priority: &str,
        expiration: &str,
        payload_json: String,
    ) -> Result<(), String> {
        let url = format!("{}/3/device/{}", base_url, device_token);

        let response = self
            .http_client
            .post(&url)
            .header("Authorization", format!("Bearer {}", jwt_token))
            .header("apns-topic", topic)
            .header("apns-push-type", push_type)
            .header("apns-priority", priority)
            .header("apns-expiration", expiration)
            .header("Content-Type", "application/json")
            .body(payload_json)
            .send()
            .await
            .map_err(|e| format!("network error: {}", e))?;

        let status = response.status();
        if status.is_success() {
            return Ok(());
        }

        let body = response.text().await.unwrap_or_default();
        let reason = serde_json::from_str::<ApnsResponse>(&body)
            .ok()
            .and_then(|r| r.reason)
            .unwrap_or_else(|| format!("{} - {}", status, body));

        Err(reason)
    }
}
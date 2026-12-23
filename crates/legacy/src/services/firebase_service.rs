// use crate::config::Config;
// use crate::errors::AppError;
// use chrono::Utc;
// use hmac::{Hmac, Mac};
// use jsonwebtoken::{Algorithm, EncodingKey, Header};
// use rsa::pkcs8::DecodePrivateKey;
// use rsa::{Pkcs1v15Sign, RsaPrivateKey};
// use serde::{Deserialize, Serialize};
// use sha2::{Digest, Sha256};
// use std::fs;
// use std::sync::{Arc, Mutex};
// use std::time::{Duration, Instant};

// // HTTP v1 API structures
// #[derive(Debug, Serialize)]
// struct FCMV1Message {
//     message: FCMV1MessagePayload,
// }

// #[derive(Debug, Serialize)]
// struct FCMV1MessagePayload {
//     token: String,
//     notification: FCMV1Notification,
//     data: Option<serde_json::Value>,
//     android: Option<FCMV1Android>,
//     apns: Option<FCMV1Apns>,
// }

// #[derive(Debug, Serialize)]
// struct FCMV1Notification {
//     title: String,
//     body: String,
// }

// #[derive(Debug, Serialize)]
// struct FCMV1Android {
//     priority: String,
//     #[serde(skip_serializing_if = "Option::is_none")]
//     notification: Option<FCMV1AndroidNotification>,
// }

// #[derive(Debug, Serialize)]
// struct FCMV1AndroidNotification {
//     #[serde(rename = "click_action", skip_serializing_if = "Option::is_none")]
//     click_action: Option<String>,
//     #[serde(skip_serializing_if = "Option::is_none")]
//     channel_id: Option<String>,
//     #[serde(skip_serializing_if = "Option::is_none")]
//     sound: Option<String>,
//     // Note: fullScreenIntent and importance are NOT supported in FCM v1 API android.notification
//     // These fields are included in the data payload instead for the mobile app to use
// }

// #[derive(Debug, Serialize)]
// struct FCMV1Apns {
//     headers: FCMV1ApnsHeaders,
//     payload: FCMV1ApnsPayload,
// }

// #[derive(Debug, Serialize)]
// struct FCMV1ApnsHeaders {
//     #[serde(rename = "apns-priority")]
//     apns_priority: String,
// }

// #[derive(Debug, Serialize)]
// struct FCMV1ApnsPayload {
//     aps: FCMV1Aps,
// }

// #[derive(Debug, Serialize)]
// struct FCMV1Aps {
//     sound: String,
//     #[serde(skip_serializing_if = "Option::is_none")]
//     category: Option<String>,
//     #[serde(skip_serializing_if = "Option::is_none")]
//     badge: Option<u32>,
//     #[serde(rename = "content-available", skip_serializing_if = "Option::is_none")]
//     content_available: Option<u32>,
// }

// #[derive(Debug, Deserialize)]
// struct FCMV1Response {
//     name: Option<String>,
// }

// // Service account structures
// #[derive(Debug, Deserialize, Clone)]
// struct FirebaseServiceAccount {
//     #[serde(rename = "type")]
//     pub service_account_type: String,
//     pub project_id: String,
//     pub private_key_id: String,
//     pub private_key: String,
//     pub client_email: String,
//     pub client_id: String,
//     pub auth_uri: String,
//     pub token_uri: String,
//     pub auth_provider_x509_cert_url: String,
//     pub client_x509_cert_url: String,
//     pub universe_domain: String,
// }

// // JWT claims for OAuth assertion
// #[derive(Debug, Serialize)]
// struct OAuthJWTClaims {
//     iss: String,   // Issuer (client_email)
//     sub: String,   // Subject (client_email)
//     aud: String,   // Audience (token_uri)
//     exp: i64,      // Expiration time
//     iat: i64,      // Issued at
//     scope: String, // OAuth scope
// }

// // OAuth token response
// #[derive(Debug, Deserialize)]
// struct OAuthTokenResponse {
//     access_token: String,
//     token_type: String,
//     expires_in: u64,
// }

// // Cached token with expiration
// struct CachedToken {
//     token: String,
//     expires_at: Instant,
// }

// pub struct FirebaseService {
//     project_id: String,
//     pub storage_bucket: String,
//     access_token: Option<String>, // Manual token override
//     service_account: Option<FirebaseServiceAccount>,
//     cached_token: Arc<Mutex<Option<CachedToken>>>,
// }

// impl FirebaseService {
//     pub fn new(config: &Config) -> Self {
//         let service_account = if let Some(ref json_content) = config.firebase.service_account_json {
//             // Load from JSON content (from base64 env var)
//             if let Ok(account) = serde_json::from_str::<FirebaseServiceAccount>(json_content) {
//                 log::debug!(
//                     "FirebaseService: Loaded service account from base64 environment variable (project_id: {}, client_email: {})",
//                     account.project_id,
//                     account.client_email
//                 );
//                 Some(account)
//             } else {
//                 log::warn!("Failed to parse Firebase service account JSON from base64 content");
//                 None
//             }
//         } else if let Some(ref path) = config.firebase.service_account_path {
//             // Load from file path
//             if let Ok(content) = fs::read_to_string(path) {
//                 if let Ok(account) = serde_json::from_str::<FirebaseServiceAccount>(&content) {
//                     log::debug!(
//                         "FirebaseService: Loaded service account from {} (project_id: {}, client_email: {})",
//                         path,
//                         account.project_id,
//                         account.client_email
//                     );
//                     Some(account)
//                 } else {
//                     log::warn!(
//                         "Failed to parse Firebase service account JSON from: {}",
//                         path
//                     );
//                     None
//                 }
//             } else {
//                 log::warn!("Failed to read Firebase service account file: {}", path);
//                 None
//             }
//         } else {
//             log::info!("FirebaseService: No service account configured, will use manual access_token if provided");
//             None
//         };

//         Self {
//             project_id: config.firebase.project_id.clone(),
//             storage_bucket: config.firebase.storage_bucket.clone(),
//             access_token: config.firebase.access_token.clone(),
//             service_account,
//             cached_token: Arc::new(Mutex::new(None)),
//         }
//     }

//     /// Generate a JWT assertion for OAuth token request
//     fn generate_jwt_assertion(&self, account: &FirebaseServiceAccount) -> Result<String, AppError> {
//         let now = Utc::now();
//         let expiry = now + chrono::Duration::hours(1);

//         let claims = OAuthJWTClaims {
//             iss: account.client_email.clone(),
//             sub: account.client_email.clone(),
//             aud: account.token_uri.clone(),
//             exp: expiry.timestamp(),
//             iat: now.timestamp(),
//             scope: "https://www.googleapis.com/auth/firebase.messaging https://www.googleapis.com/auth/cloud-platform".to_string(),
//         };

//         // Parse the private key from PEM format
//         let private_key = account.private_key.replace("\\n", "\n");

//         // Create header for RS256 algorithm
//         let mut header = Header::new(Algorithm::RS256);
//         header.typ = Some("JWT".to_string());

//         // Encode JWT using RSA private key
//         let encoding_key = EncodingKey::from_rsa_pem(private_key.as_bytes()).map_err(|e| {
//             AppError::ConfigurationError(format!("Failed to parse private key: {}", e))
//         })?;

//         let jwt = jsonwebtoken::encode(&header, &claims, &encoding_key)
//             .map_err(|e| AppError::InternalServerError(format!("Failed to generate JWT: {}", e)))?;

//         log::debug!(
//             "JWT assertion generated successfully (expires at: {}, scope: {})",
//             expiry.to_rfc3339(),
//             claims.scope
//         );

//         Ok(jwt)
//     }

//     /// Exchange JWT assertion for OAuth access token
//     async fn get_oauth_token(&self, account: &FirebaseServiceAccount) -> Result<String, AppError> {
//         let assertion = self.generate_jwt_assertion(account)?;

//         let client = reqwest::Client::new();
//         let params = [
//             ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
//             ("assertion", &assertion),
//         ];

//         log::info!("Requesting OAuth token from: {}", account.token_uri);

//         let response = client
//             .post(&account.token_uri)
//             .form(&params)
//             .send()
//             .await
//             .map_err(|e| {
//                 AppError::InternalServerError(format!("OAuth token request failed: {}", e))
//             })?;

//         let status = response.status();
//         let response_text = response.text().await.unwrap_or_default();

//         if !status.is_success() {
//             log::error!("OAuth token request failed: {} - {}", status, response_text);
//             return Err(AppError::ConfigurationError(format!(
//                 "Failed to get OAuth token: {} - {}",
//                 status, response_text
//             )));
//         }

//         let token_response: OAuthTokenResponse =
//             serde_json::from_str(&response_text).map_err(|e| {
//                 AppError::InternalServerError(format!("Failed to parse OAuth response: {}", e))
//             })?;

//         log::info!(
//             "OAuth token received successfully (expires_in: {} seconds, token_type: {})",
//             token_response.expires_in,
//             token_response.token_type
//         );

//         Ok(token_response.access_token)
//     }

//     /// Get OAuth access token (with caching)
//     async fn get_access_token(&self) -> Result<String, AppError> {
//         // If manual token is provided, use it
//         if let Some(ref token) = self.access_token {
//             return Ok(token.clone());
//         }

//         // Check if we have a service account
//         let account = self.service_account.as_ref().ok_or_else(|| {
//             AppError::ConfigurationError(
//                 "No service account or access token configured".to_string(),
//             )
//         })?;

//         // Check cached token
//         {
//             let cached = self.cached_token.lock().unwrap();
//             if let Some(ref cached_token) = *cached {
//                 // If token expires in more than 5 minutes, use cached token
//                 let time_remaining = cached_token.expires_at.duration_since(Instant::now());
//                 if time_remaining > Duration::from_secs(300) {
//                     log::info!(
//                         "Using cached OAuth token (expires in {} seconds)",
//                         time_remaining.as_secs()
//                     );
//                     return Ok(cached_token.token.clone());
//                 } else {
//                     log::info!(
//                         "Cached OAuth token expired or expiring soon (remaining: {} seconds), generating new token",
//                         time_remaining.as_secs()
//                     );
//                 }
//             }
//         }

//         // Generate new token
//         log::info!(
//             "Generating new OAuth token from service account (client_email: {})",
//             account.client_email
//         );
//         let token = self.get_oauth_token(account).await?;
//         log::info!(
//             "OAuth token generated successfully (length: {} chars)",
//             token.len()
//         );

//         // Cache the token (expires in 55 minutes to be safe, Google tokens typically last 1 hour)
//         let mut cached = self.cached_token.lock().unwrap();
//         *cached = Some(CachedToken {
//             token: token.clone(),
//             expires_at: Instant::now() + Duration::from_secs(60 * 60),
//         });

//         Ok(token)
//     }

//     /// Send a push notification to a single device using FCM HTTP v1 API
//     pub async fn send_notification(
//         &self,
//         device_token: &str,
//         title: &str,
//         body: &str,
//         data: Option<serde_json::Value>,
//     ) -> Result<(), AppError> {
//         if self.project_id.is_empty() {
//             log::warn!("Firebase project_id not configured, skipping FCM notification");
//             return Ok(());
//         }

//         if device_token.is_empty() {
//             log::warn!("Device token is empty, skipping FCM notification");
//             return Ok(());
//         }

//         // Send via HTTP v1 API
//         self.send_notification_v1(device_token, title, body, data)
//             .await
//     }

//     /// Send a call notification with action buttons and deep links
//     pub async fn send_call_notification(
//         &self,
//         device_token: &str,
//         title: &str,
//         body: &str,
//         data: serde_json::Value,
//         accept_deep_link: Option<String>,
//         end_deep_link: Option<String>,
//         default_deep_link: Option<String>,
//     ) -> Result<(), AppError> {
//         if self.project_id.is_empty() {
//             log::warn!("Firebase project_id not configured, skipping FCM notification");
//             return Ok(());
//         }

//         if device_token.is_empty() {
//             log::warn!("Device token is empty, skipping FCM notification");
//             return Ok(());
//         }

//         // Get default deep link for click action (notification body click)
//         let click_action = default_deep_link.clone().unwrap_or_else(|| {
//             // Extract from data if available
//             data.get("default_deep_link")
//                 .and_then(|v| v.as_str())
//                 .map(|s| s.to_string())
//                 .unwrap_or_else(|| "kudicall://call".to_string())
//         });

//         // Send via HTTP v1 API with call-specific configuration
//         self.send_call_notification_v1(
//             device_token,
//             title,
//             body,
//             data,
//             click_action,
//             accept_deep_link,
//             end_deep_link,
//         )
//         .await
//     }

//     /// Send notification using FCM HTTP v1 API
//     async fn send_notification_v1(
//         &self,
//         device_token: &str,
//         title: &str,
//         body: &str,
//         data: Option<serde_json::Value>,
//     ) -> Result<(), AppError> {
//         // Get OAuth access token (automatically generated from service account if configured)
//         log::info!("Getting OAuth access token for FCM notification");
//         let access_token = self.get_access_token().await?;
//         log::info!(
//             "OAuth access token retrieved (length: {} chars)",
//             access_token.len()
//         );

//         let notification = FCMV1Notification {
//             title: title.to_string(),
//             body: body.to_string(),
//         };

//         let message = FCMV1Message {
//             message: FCMV1MessagePayload {
//                 token: device_token.to_string(),
//                 notification,
//                 data,
//                 android: Some(FCMV1Android {
//                     priority: "high".to_string(),
//                     notification: None,
//                 }),
//                 apns: Some(FCMV1Apns {
//                     headers: FCMV1ApnsHeaders {
//                         apns_priority: "10".to_string(),
//                     },
//                     payload: FCMV1ApnsPayload {
//                         aps: FCMV1Aps {
//                             sound: "default".to_string(),
//                             category: None,
//                             badge: None,
//                             content_available: None,
//                         },
//                     },
//                 }),
//             },
//         };

//         let client = reqwest::Client::new();
//         let url = format!(
//             "https://fcm.googleapis.com/v1/projects/{}/messages:send",
//             self.project_id
//         );

//         log::info!(
//             "Sending FCM notification via HTTP v1 API to device (token length: {} chars, first 20: {}...), project_id: {}",
//             device_token.len(),
//             if device_token.len() > 20 { &device_token[..20] } else { device_token },
//             self.project_id
//         );

//         let response = client
//             .post(&url)
//             .header("Authorization", format!("Bearer {}", access_token))
//             .header("Content-Type", "application/json")
//             .json(&message)
//             .send()
//             .await
//             .map_err(|e| {
//                 AppError::InternalServerError(format!("FCM v1 API request failed: {}", e))
//             })?;

//         let status = response.status();
//         let response_text = response.text().await.unwrap_or_default();

//         if !status.is_success() {
//             log::error!("FCM HTTP v1 API error: {} - {}", status, response_text);

//             let error_msg = if status == 401 {
//                 // Check if it's a third-party auth error
//                 if response_text.contains("THIRD_PARTY_AUTH_ERROR")
//                     || response_text.contains("APNS")
//                     || response_text.contains("Web Push")
//                 {
//                     format!(
//                         "FCM HTTP v1 API returned 401 with THIRD_PARTY_AUTH_ERROR. This usually means:\n\
//                         - For iOS: APNS credentials are not configured in Firebase Console (Project Settings > Cloud Messaging > Apple app configuration)\n\
//                         - For Web: Web Push credentials are not configured in Firebase Console\n\
//                         - Or the device token format is invalid (check device token starts with expected prefix)\n\
//                         Device token (first 20 chars): {}...\n\
//                         Response: {}",
//                         if device_token.len() > 20 { &device_token[..20] } else { device_token },
//                         response_text
//                     )
//                 } else {
//                     format!(
//                         "FCM HTTP v1 API returned 401 Unauthorized. The access token is invalid or expired.\n\
//                         Please verify your FIREBASE_ACCESS_TOKEN or service account configuration.\n\
//                         Response: {}",
//                         response_text
//                     )
//                 }
//             } else if status == 404 {
//                 format!(
//                     "FCM HTTP v1 API returned 404. Project ID '{}' not found or Cloud Messaging API not enabled.\n\
//                     Please verify your FIREBASE_PROJECT_ID and ensure Cloud Messaging API is enabled.\n\
//                     Response: {}",
//                     self.project_id, response_text
//                 )
//             } else {
//                 format!("FCM HTTP v1 API error: {} - {}", status, response_text)
//             };

//             return Err(AppError::InternalServerError(error_msg));
//         }

//         // Parse response
//         if let Ok(fcm_response) = serde_json::from_str::<FCMV1Response>(&response_text) {
//             if let Some(name) = fcm_response.name {
//                 log::info!(
//                     "FCM notification sent successfully via HTTP v1 API. Message name: {}",
//                     name
//                 );
//             }
//         }

//         Ok(())
//     }

//     /// Send call notification with deep links and click actions using FCM HTTP v1 API
//     async fn send_call_notification_v1(
//         &self,
//         device_token: &str,
//         title: &str,
//         body: &str,
//         data: serde_json::Value,
//         click_action: String,
//         accept_deep_link: Option<String>,
//         end_deep_link: Option<String>,
//     ) -> Result<(), AppError> {
//         // Get OAuth access token
//         log::info!("Getting OAuth access token for FCM call notification");
//         let access_token = self.get_access_token().await?;

//         let notification = FCMV1Notification {
//             title: title.to_string(),
//             body: body.to_string(),
//         };

//         // Android: Set click_action to default deep link (notification body click)
//         let android_notification = FCMV1AndroidNotification {
//             click_action: Some(click_action.clone()),
//             channel_id: Some("call_notifications".to_string()),
//             sound: Some("default".to_string()),
//             // fullScreenIntent and importance are handled by the app, not FCM
//         };

//         let message = FCMV1Message {
//             message: FCMV1MessagePayload {
//                 token: device_token.to_string(),
//                 notification,
//                 data: Some(data),
//                 android: Some(FCMV1Android {
//                     priority: "high".to_string(),
//                     notification: Some(android_notification),
//                 }),
//                 apns: Some(FCMV1Apns {
//                     headers: FCMV1ApnsHeaders {
//                         apns_priority: "10".to_string(),
//                     },
//                     payload: FCMV1ApnsPayload {
//                         aps: FCMV1Aps {
//                             sound: "default".to_string(),
//                             category: Some("INCOMING_CALL".to_string()),
//                             badge: None,
//                             content_available: Some(1), // ADD THIS - For background wake-up on iOS
//                         },
//                     },
//                 }),
//             },
//         };

//         let client = reqwest::Client::new();
//         let url = format!(
//             "https://fcm.googleapis.com/v1/projects/{}/messages:send",
//             self.project_id
//         );

//         log::info!(
//             "Sending FCM call notification via HTTP v1 API (token length: {} chars, click_action: {})",
//             device_token.len(),
//             click_action
//         );

//         let response = client
//             .post(&url)
//             .header("Authorization", format!("Bearer {}", access_token))
//             .header("Content-Type", "application/json")
//             .json(&message)
//             .send()
//             .await
//             .map_err(|e| {
//                 AppError::InternalServerError(format!("FCM v1 API request failed: {}", e))
//             })?;

//         let status = response.status();
//         let response_text = response.text().await.unwrap_or_default();

//         if !status.is_success() {
//             log::error!(
//                 "FCM HTTP v1 API error for call notification: {} - {}",
//                 status,
//                 response_text
//             );
//             let error_msg = format!("FCM HTTP v1 API error: {} - {}", status, response_text);
//             return Err(AppError::InternalServerError(error_msg));
//         }

//         // Parse response
//         if let Ok(fcm_response) = serde_json::from_str::<FCMV1Response>(&response_text) {
//             if let Some(name) = fcm_response.name {
//                 log::info!(
//                     "FCM call notification sent successfully via HTTP v1 API. Message name: {}",
//                     name
//                 );
//             }
//         }

//         Ok(())
//     }

//     /// Send a silent data-only push notification (for cart sync, background tasks, etc.)
//     /// Uses high priority and content_available flag to wake the app in background
//     pub async fn send_silent_data_push(
//         &self,
//         device_token: &str,
//         data: serde_json::Value,
//     ) -> Result<(), AppError> {
//         if self.project_id.is_empty() {
//             log::warn!("Firebase project_id not configured, skipping silent FCM push");
//             return Err(AppError::ConfigurationError(
//                 "Firebase not configured".to_string(),
//             ));
//         }

//         log::info!(
//             "[FCM] Sending silent data push to device token: {}...",
//             if device_token.len() > 8 {
//                 &device_token[..8]
//             } else {
//                 device_token
//             }
//         );

//         // Get access token
//         let access_token = self.get_access_token().await?;

//         // Build FCM v1 message - data-only, no notification object
//         // This ensures it's delivered silently in the background
//         let message = FCMV1Message {
//             message: FCMV1MessagePayload {
//                 token: device_token.to_string(),
//                 notification: FCMV1Notification {
//                     title: String::new(),
//                     body: String::new(),
//                 },
//                 data: Some(data.clone()),
//                 android: Some(FCMV1Android {
//                     priority: "high".to_string(),
//                     notification: None, // No notification for silent push
//                 }),
//                 apns: Some(FCMV1Apns {
//                     headers: FCMV1ApnsHeaders {
//                         apns_priority: "5".to_string(), // Priority 5 for background
//                     },
//                     payload: FCMV1ApnsPayload {
//                         aps: FCMV1Aps {
//                             sound: String::new(),
//                             category: None,
//                             badge: None,
//                             content_available: Some(1), // Wake app in background
//                         },
//                     },
//                 }),
//             },
//         };

//         let client = reqwest::Client::new();
//         let url = format!(
//             "https://fcm.googleapis.com/v1/projects/{}/messages:send",
//             self.project_id
//         );

//         log::debug!("[FCM] Silent push data: {:?}", data);

//         let response = client
//             .post(&url)
//             .header("Authorization", format!("Bearer {}", access_token))
//             .header("Content-Type", "application/json")
//             .json(&message)
//             .send()
//             .await
//             .map_err(|e| {
//                 AppError::InternalServerError(format!("FCM v1 API request failed: {}", e))
//             })?;

//         let status = response.status();
//         let response_text = response.text().await.unwrap_or_default();

//         if !status.is_success() {
//             log::error!(
//                 "[FCM] Silent push error: {} - {}",
//                 status,
//                 response_text
//             );
//             let error_msg = format!("FCM HTTP v1 API error: {} - {}", status, response_text);
//             return Err(AppError::InternalServerError(error_msg));
//         }

//         // Parse response
//         if let Ok(fcm_response) = serde_json::from_str::<FCMV1Response>(&response_text) {
//             if let Some(name) = fcm_response.name {
//                 log::info!(
//                     "[FCM] ✅ Silent data push sent successfully. Message name: {}",
//                     name
//                 );
//             }
//         }

//         Ok(())
//     }

//     /// Send notifications to multiple devices using HTTP v1 API
//     /// Note: HTTP v1 API doesn't support batch, so this sends individual notifications
//     pub async fn send_to_multiple_devices(
//         &self,
//         device_tokens: Vec<String>,
//         title: &str,
//         body: &str,
//         data: Option<serde_json::Value>,
//     ) -> Result<(), AppError> {
//         if device_tokens.is_empty() {
//             return Ok(());
//         }

//         if self.project_id.is_empty() {
//             log::warn!("Firebase project_id not configured, skipping batch FCM notifications");
//             return Ok(());
//         }

//         log::info!(
//             "Sending notifications to {} devices using HTTP v1 API",
//             device_tokens.len()
//         );

//         // Send individual notifications using HTTP v1 API
//         // Note: We continue even if some fail, to maximize delivery
//         let mut success_count = 0;
//         let mut failure_count = 0;

//         for device_token in device_tokens {
//             match self
//                 .send_notification_v1(&device_token, title, body, data.clone())
//                 .await
//             {
//                 Ok(()) => {
//                     success_count += 1;
//                 }
//                 Err(e) => {
//                     failure_count += 1;
//                     log::warn!(
//                         "Failed to send notification to device {}: {}",
//                         device_token,
//                         e
//                     );
//                     // Continue with other devices
//                 }
//             }
//         }

//         log::info!(
//             "Batch notification completed: {} succeeded, {} failed out of {} total",
//             success_count,
//             failure_count,
//             success_count + failure_count
//         );

//         // Return success even if some failed, to avoid breaking the caller
//         // Individual failures are already logged
//         Ok(())
//     }

//     /// Upload a file to Firebase Storage
//     pub async fn upload_to_storage(
//         &self,
//         file_name: &str,
//         data: bytes::Bytes,
//         content_type: &str,
//         path: &str,
//     ) -> Result<String, AppError> {
//         let access_token = self.get_access_token().await?;
        
//         // Clean path and combine with file name
//         let full_path = if path.is_empty() {
//             file_name.to_string()
//         } else {
//             let path = path.trim_matches('/');
//             format!("{}/{}", path, file_name)
//         };
        
//         // URL encode the path for the API
//         let encoded_path = urlencoding::encode(&full_path);
        
//         let client = reqwest::Client::new();
//         let url = format!(
//             "https://storage.googleapis.com/upload/storage/v1/b/{}/o?uploadType=media&name={}",
//             self.storage_bucket, encoded_path
//         );

//         log::info!("Uploading to Firebase Storage: {}/{}", self.storage_bucket, full_path);

//         let response = client
//             .post(&url)
//             .header("Authorization", format!("Bearer {}", access_token))
//             .header("Content-Type", content_type)
//             .body(data)
//             .send()
//             .await
//             .map_err(|e| AppError::InternalServerError(format!("Firebase Storage upload failed: {}", e)))?;

//         if !response.status().is_success() {
//             let status = response.status();
//             let error_text = response.text().await.unwrap_or_default();
//             log::error!("Firebase Storage error: {} - {}", status, error_text);
//             return Err(AppError::InternalServerError(format!("Firebase Storage error: {} - {}", status, error_text)));
//         }

//         // Return the public URL
//         // Firebase Storage typical public URL format: https://firebasestorage.googleapis.com/v0/b/<bucket>/o/<encoded-path>?alt=media
//         let public_url = format!(
//             "https://firebasestorage.googleapis.com/v0/b/{}/o/{}?alt=media",
//             self.storage_bucket, encoded_path
//         );

//         log::info!("Successfully uploaded to Firebase Storage: {}", public_url);
//         Ok(public_url)
//     }

//     /// Delete a file from Firebase Storage
//     pub async fn delete_from_storage(&self, file_path: &str) -> Result<(), AppError> {
//         let access_token = self.get_access_token().await?;
        
//         // URL encode the path for the API
//         let encoded_path = urlencoding::encode(file_path.trim_matches('/'));
        
//         let client = reqwest::Client::new();
//         let url = format!(
//             "https://storage.googleapis.com/storage/v1/b/{}/o/{}",
//             self.storage_bucket, encoded_path
//         );

//         log::info!("Deleting from Firebase Storage: {}/{}", self.storage_bucket, file_path);

//         let response = client
//             .delete(&url)
//             .header("Authorization", format!("Bearer {}", access_token))
//             .send()
//             .await
//             .map_err(|e| AppError::InternalServerError(format!("Firebase Storage deletion failed: {}", e)))?;

//         if !response.status().is_success() {
//             let status = response.status();
//             let error_text = response.text().await.unwrap_or_default();
            
//             // If the file doesn't exist, we consider it a success for deletion purposes
//             if status == reqwest::StatusCode::NOT_FOUND {
//                 log::warn!("File not found in Firebase Storage: {}", file_path);
//                 return Ok(());
//             }
            
//             log::error!("Firebase Storage deletion error: {} - {}", status, error_text);
//             return Err(AppError::InternalServerError(format!("Firebase Storage deletion error: {} - {}", status, error_text)));
//         }

//             log::info!("Successfully deleted from Firebase Storage: {}", file_path);
//         Ok(())
//     }

//     /// Generate a V4 signed URL for direct upload to Firebase Storage
//     pub async fn generate_signed_upload_url(
//         &self,
//         file_path: &str,
//         content_type: &str,
//     ) -> Result<String, AppError> {
//         let account = self.service_account.as_ref().ok_or_else(|| {
//             AppError::ConfigurationError("Service account required for signing URLs".to_string())
//         })?;

//         let now = Utc::now();
//         let timestamp = now.format("%Y%m%dT%H%M%SZ").to_string();
//         let datestamp = now.format("%Y%m%d").to_string();
//         let expiration = 3600; // 1 hour

//         let path = file_path.trim_start_matches('/');
//         let host = "storage.googleapis.com";
        
//         // GCS V4 signing expects the path to be encoded but slashes preserved
//         let encoded_path: String = path
//             .split('/')
//             .map(|segment| urlencoding::encode(segment).to_string())
//             .collect::<Vec<String>>()
//             .join("/");
            
//         let canonical_uri = format!("/{}/{}", self.storage_bucket, encoded_path);
        
//         let credential_scope = format!("{}/auto/storage/goog4_request", datestamp);
//         let canonical_querystring = format!(
//             "X-Goog-Algorithm=GOOG4-RSA-SHA256&X-Goog-Credential={}%2F{}&X-Goog-Date={}&X-Goog-Expires={}&X-Goog-SignedHeaders=content-type%3Bhost",
//             urlencoding::encode(&account.client_email),
//             urlencoding::encode(&credential_scope),
//             timestamp,
//             expiration
//         );

//         let canonical_headers = format!("content-type:{}\nhost:{}\n", content_type, host);
//         let signed_headers = "content-type;host";
        
//         // Use "UNSIGNED-PAYLOAD" for resumable or multi-part if needed, 
//         // but for simple direct PUT it's often better to just hash or use UNSIGNED-PAYLOAD.
//         let payload_hash = "UNSIGNED-PAYLOAD";

//         let canonical_request = format!(
//             "PUT\n{}\n{}\n{}\n{}\n{}",
//             canonical_uri,
//             canonical_querystring,
//             canonical_headers,
//             signed_headers,
//             payload_hash
//         );

//         let mut hasher = Sha256::new();
//         hasher.update(canonical_request.as_bytes());
//         let canonical_request_hash = hex::encode(hasher.finalize());

//         let string_to_sign = format!(
//             "GOOG4-RSA-SHA256\n{}\n{}\n{}",
//             timestamp,
//             credential_scope,
//             canonical_request_hash
//         );

//         // Sign the string
//         let private_key_pem = account.private_key.replace("\\n", "\n");
//         let priv_key = RsaPrivateKey::from_pkcs8_pem(&private_key_pem)
//             .map_err(|e| AppError::InternalServerError(format!("Failed to parse private key for signing: {}", e)))?;
        
//         let mut hasher = Sha256::new();
//         hasher.update(string_to_sign.as_bytes());
//         let hashed = hasher.finalize();

//         let signature = priv_key
//             .sign(Pkcs1v15Sign::new::<Sha256>(), &hashed)
//             .map_err(|e| AppError::InternalServerError(format!("Signing failed: {}", e)))?;
        
//         let encoded_signature = hex::encode(signature);

//         let signed_url = format!(
//             "https://{}{}?{}&X-Goog-Signature={}",
//             host,
//             canonical_uri,
//             canonical_querystring,
//             encoded_signature
//         );

//         log::info!("Generated signed upload URL for path: {}", path);
//         Ok(signed_url)
//     }

//     /// List buckets for the project (helper to find the correct bucket name)
//     pub async fn list_buckets(&self) -> Result<Vec<String>, AppError> {
//         let access_token = self.get_access_token().await?;
//         let client = reqwest::Client::new();
//         let url = format!(
//             "https://storage.googleapis.com/storage/v1/b?project={}",
//             self.project_id
//         );

//         let response = client
//             .get(&url)
//             .header("Authorization", format!("Bearer {}", access_token))
//             .send()
//             .await
//             .map_err(|e| AppError::InternalServerError(format!("Failed to list buckets: {}", e)))?;

//         let status = response.status();
//         println!("List buckets status: {}", status);
//         let body_text = response.text().await.map_err(|e| AppError::InternalServerError(format!("Failed to read list buckets response body: {}", e)))?;
//         println!("List buckets raw body: {}", body_text);

//         if !status.is_success() {
//             return Err(AppError::InternalServerError(format!("List buckets error: {} - {}", status, body_text)));
//         }

//         #[derive(Deserialize)]
//         struct BucketList {
//             items: Option<Vec<Bucket>>,
//         }
//         #[derive(Deserialize)]
//         struct Bucket {
//             id: String,
//         }

//         let list: BucketList = serde_json::from_str(&body_text).map_err(|e| {
//             AppError::SerializationError(format!("Failed to parse bucket list: {}", e))
//         })?;

//         Ok(list.items.unwrap_or_default().into_iter().map(|b| b.id).collect())
//     }
// }

// #[cfg(test)]
// mod tests {
//     use super::*;
//     use crate::config::Config;
//     use bytes::Bytes;

//     #[tokio::test]
//     #[ignore] // Integration test requires valid credentials
//     async fn test_firebase_storage_integration() {
//         dotenv::dotenv().ok();
//         let config = Config::from_env();
//         let service = FirebaseService::new(&config);

//         let test_data = Bytes::from("Hello Firebase Storage Integration Test");
//         let file_name = format!("test_{}.txt", uuid::Uuid::new_v4());
//         let path = "tests/integration";
//         let content_type = "text/plain";

//         // Test Upload
//         let url = service.upload_to_storage(&file_name, test_data, content_type, path).await.expect("Upload failed");
//         println!("Uploaded URL: {}", url);
//         assert!(url.contains(&service.storage_bucket));
//         assert!(url.contains(&*urlencoding::encode(file_name.as_str())));

//         // Test Deletion
//         let full_path = format!("{}/{}", path, file_name);
//         service.delete_from_storage(&full_path).await.expect("Deletion failed");
//     }

//     #[tokio::test]
//     #[ignore]
//     async fn test_list_buckets() {
//         dotenv::dotenv().ok();
//         let config = Config::from_env();
//         let service = FirebaseService::new(&config);
        
//         match service.list_buckets().await {
//             Ok(buckets) => {
//                 println!("Available buckets for project {}: {:?}", service.project_id, buckets);
//             },
//             Err(e) => {
//                 println!("Error listing buckets: {:?}", e);
//             }
//         }
//     }

//     #[tokio::test]
//     #[ignore]
//     async fn test_generate_signed_url() {
//         dotenv::dotenv().ok();
//         let config = Config::from_env();
//         let service = FirebaseService::new(&config);
        
//         // Use a unique path to avoid collisions
//         let path = format!("tests/integration/test_{}.jpg", uuid::Uuid::new_v4());
//         let content_type = "image/jpeg";
        
//         println!("Testing signed URL generation for bucket: {}", service.storage_bucket);
//         println!("Testing signed URL generation for path: {}", path);
        
//         match service.generate_signed_upload_url(&path, content_type).await {
//             Ok(url) => {
//                 println!("Generated Signed URL: {}", url);
//                 assert!(url.contains("storage.googleapis.com"));
//                 assert!(url.contains("X-Goog-Signature="));
                
//                 // Perform actual upload to verify the URL is valid
//                 let client = reqwest::Client::new();
//                 let dummy_data = vec![0u8; 100]; // 100 bytes of dummy data
                
//                 let response = client.put(&url)
//                     .header("Content-Type", content_type)
//                     .body(dummy_data)
//                     .send()
//                     .await
//                     .expect("Failed to send PUT request");
                
//                 let status = response.status();
//                 println!("Upload status: {}", status);
                
//                 if !status.is_success() {
//                     let error_body = response.text().await.unwrap_or_else(|_| "Could not read error body".to_string());
//                     println!("Error body: {}", error_body);
//                 }
                
//                 assert!(status.is_success(), "Upload failed with status: {}", status);
                
//                 // Cleanup
//                 println!("Cleaning up test file...");
//                 service.delete_from_storage(&path).await.expect("Failed to delete test file");
//             },
//             Err(e) => {
//                 panic!("Failed to generate signed URL: {:?}", e);
//             }
//         }
//     }
// }


use crate::config::Config;
use crate::errors::AppError;
use chrono::Utc;
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use rsa::pkcs8::DecodePrivateKey;
use rsa::{Pkcs1v15Sign, RsaPrivateKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::fs;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

// ── FCM HTTP v1 message structures ──────────────────────────────────────────

#[derive(Debug, Serialize)]
struct FCMV1Message {
    message: FCMV1MessagePayload,
}

#[derive(Debug, Serialize)]
struct FCMV1MessagePayload {
    token: String,
    // FIX: Make `notification` optional so data-only (silent) pushes can omit
    // the notification block entirely.  When a notification block is present,
    // FCM treats the message as a display notification and delivers it via the
    // system tray rather than waking the app silently in the background.
    #[serde(skip_serializing_if = "Option::is_none")]
    notification: Option<FCMV1Notification>,
    #[serde(skip_serializing_if = "Option::is_none")]
    data: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    android: Option<FCMV1Android>,
    #[serde(skip_serializing_if = "Option::is_none")]
    apns: Option<FCMV1Apns>,
}

#[derive(Debug, Serialize)]
struct FCMV1Notification {
    title: String,
    body: String,
}

#[derive(Debug, Serialize)]
struct FCMV1Android {
    priority: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    notification: Option<FCMV1AndroidNotification>,
}

#[derive(Debug, Serialize)]
struct FCMV1AndroidNotification {
    #[serde(rename = "click_action", skip_serializing_if = "Option::is_none")]
    click_action: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    channel_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sound: Option<String>,
}

#[derive(Debug, Serialize)]
struct FCMV1Apns {
    headers: FCMV1ApnsHeaders,
    payload: FCMV1ApnsPayload,
}

#[derive(Debug, Serialize)]
struct FCMV1ApnsHeaders {
    #[serde(rename = "apns-priority")]
    apns_priority: String,
}

#[derive(Debug, Serialize)]
struct FCMV1ApnsPayload {
    aps: FCMV1Aps,
}

#[derive(Debug, Serialize)]
struct FCMV1Aps {
    // FIX: `sound` is now Option<String> with skip_serializing_if so that
    // silent/background pushes can omit it entirely.  Sending an empty string
    // is invalid and causes APNs (via FCM) to reject or mishandle the payload.
    #[serde(skip_serializing_if = "Option::is_none")]
    sound: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    badge: Option<u32>,
    #[serde(rename = "content-available", skip_serializing_if = "Option::is_none")]
    content_available: Option<u32>,
}

#[derive(Debug, Deserialize)]
struct FCMV1Response {
    name: Option<String>,
}

// ── Firebase service account structures ─────────────────────────────────────

#[derive(Debug, Deserialize, Clone)]
struct FirebaseServiceAccount {
    #[serde(rename = "type")]
    pub service_account_type: String,
    pub project_id: String,
    pub private_key_id: String,
    pub private_key: String,
    pub client_email: String,
    pub client_id: String,
    pub auth_uri: String,
    pub token_uri: String,
    pub auth_provider_x509_cert_url: String,
    pub client_x509_cert_url: String,
    pub universe_domain: String,
}

#[derive(Debug, Serialize)]
struct OAuthJWTClaims {
    iss: String,
    sub: String,
    aud: String,
    exp: i64,
    iat: i64,
    scope: String,
}

#[derive(Debug, Deserialize)]
struct OAuthTokenResponse {
    access_token: String,
    token_type: String,
    expires_in: u64,
}

struct CachedToken {
    token: String,
    expires_at: Instant,
}

pub struct FirebaseService {
    project_id: String,
    pub storage_bucket: String,
    access_token: Option<String>,
    service_account: Option<FirebaseServiceAccount>,
    cached_token: Arc<Mutex<Option<CachedToken>>>,
}

impl FirebaseService {
    pub fn new(config: &Config) -> Self {
        let service_account =
            if let Some(ref json_content) = config.firebase.service_account_json {
                match serde_json::from_str::<FirebaseServiceAccount>(json_content) {
                    Ok(account) => {
                        log::debug!(
                            "FirebaseService: loaded service account from base64 env var \
                             (project_id: {}, client_email: {})",
                            account.project_id,
                            account.client_email
                        );
                        Some(account)
                    }
                    Err(_) => {
                        log::warn!(
                            "Failed to parse Firebase service account JSON from base64 content"
                        );
                        None
                    }
                }
            } else if let Some(ref path) = config.firebase.service_account_path {
                match fs::read_to_string(path) {
                    Ok(content) => match serde_json::from_str::<FirebaseServiceAccount>(&content) {
                        Ok(account) => {
                            log::debug!(
                                "FirebaseService: loaded service account from {} \
                                 (project_id: {}, client_email: {})",
                                path,
                                account.project_id,
                                account.client_email
                            );
                            Some(account)
                        }
                        Err(_) => {
                            log::warn!(
                                "Failed to parse Firebase service account JSON from: {}",
                                path
                            );
                            None
                        }
                    },
                    Err(_) => {
                        log::warn!("Failed to read Firebase service account file: {}", path);
                        None
                    }
                }
            } else {
                log::info!(
                    "FirebaseService: no service account configured, \
                     will use manual access_token if provided"
                );
                None
            };

        Self {
            project_id: config.firebase.project_id.clone(),
            storage_bucket: config.firebase.storage_bucket.clone(),
            access_token: config.firebase.access_token.clone(),
            service_account,
            cached_token: Arc::new(Mutex::new(None)),
        }
    }

    fn generate_jwt_assertion(&self, account: &FirebaseServiceAccount) -> Result<String, AppError> {
        let now = Utc::now();
        let expiry = now + chrono::Duration::hours(1);

        let claims = OAuthJWTClaims {
            iss: account.client_email.clone(),
            sub: account.client_email.clone(),
            aud: account.token_uri.clone(),
            exp: expiry.timestamp(),
            iat: now.timestamp(),
            scope: "https://www.googleapis.com/auth/firebase.messaging \
                    https://www.googleapis.com/auth/cloud-platform"
                .to_string(),
        };

        let private_key = account.private_key.replace("\\n", "\n");
        let mut header = Header::new(Algorithm::RS256);
        header.typ = Some("JWT".to_string());

        let encoding_key = EncodingKey::from_rsa_pem(private_key.as_bytes()).map_err(|e| {
            AppError::ConfigurationError(format!("Failed to parse private key: {}", e))
        })?;

        let jwt = jsonwebtoken::encode(&header, &claims, &encoding_key)
            .map_err(|e| AppError::InternalServerError(format!("Failed to generate JWT: {}", e)))?;

        Ok(jwt)
    }

    async fn get_oauth_token(&self, account: &FirebaseServiceAccount) -> Result<String, AppError> {
        let assertion = self.generate_jwt_assertion(account)?;

        let client = reqwest::Client::new();
        let params = [
            ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
            ("assertion", &assertion),
        ];

        log::info!("Requesting OAuth token from: {}", account.token_uri);

        let response = client
            .post(&account.token_uri)
            .form(&params)
            .send()
            .await
            .map_err(|e| {
                AppError::InternalServerError(format!("OAuth token request failed: {}", e))
            })?;

        let status = response.status();
        let response_text = response.text().await.unwrap_or_default();

        if !status.is_success() {
            log::error!("OAuth token request failed: {} - {}", status, response_text);
            return Err(AppError::ConfigurationError(format!(
                "Failed to get OAuth token: {} - {}",
                status, response_text
            )));
        }

        let token_response: OAuthTokenResponse =
            serde_json::from_str(&response_text).map_err(|e| {
                AppError::InternalServerError(format!("Failed to parse OAuth response: {}", e))
            })?;

        log::info!(
            "OAuth token received (expires_in: {}s, type: {})",
            token_response.expires_in,
            token_response.token_type
        );

        Ok(token_response.access_token)
    }

    async fn get_access_token(&self) -> Result<String, AppError> {
        if let Some(ref token) = self.access_token {
            return Ok(token.clone());
        }

        let account = self.service_account.as_ref().ok_or_else(|| {
            AppError::ConfigurationError(
                "No service account or access token configured".to_string(),
            )
        })?;

        {
            let cached = self.cached_token.lock().unwrap();
            if let Some(ref cached_token) = *cached {
                let time_remaining = cached_token.expires_at.duration_since(Instant::now());
                if time_remaining > Duration::from_secs(300) {
                    log::info!(
                        "Using cached OAuth token (expires in {}s)",
                        time_remaining.as_secs()
                    );
                    return Ok(cached_token.token.clone());
                }
            }
        }

        log::info!(
            "Generating new OAuth token from service account (client_email: {})",
            account.client_email
        );
        let token = self.get_oauth_token(account).await?;

        let mut cached = self.cached_token.lock().unwrap();
        *cached = Some(CachedToken {
            token: token.clone(),
            expires_at: Instant::now() + Duration::from_secs(55 * 60),
        });

        Ok(token)
    }

    /// Send a push notification to a single device using FCM HTTP v1 API.
    pub async fn send_notification(
        &self,
        device_token: &str,
        title: &str,
        body: &str,
        data: Option<serde_json::Value>,
    ) -> Result<(), AppError> {
        if self.project_id.is_empty() {
            log::warn!("Firebase project_id not configured, skipping FCM notification");
            return Ok(());
        }
        if device_token.is_empty() {
            log::warn!("Device token is empty, skipping FCM notification");
            return Ok(());
        }
        self.send_notification_v1(device_token, title, body, data)
            .await
    }

    /// Send a call notification with action buttons and deep links.
    pub async fn send_call_notification(
        &self,
        device_token: &str,
        title: &str,
        body: &str,
        data: serde_json::Value,
        accept_deep_link: Option<String>,
        end_deep_link: Option<String>,
        default_deep_link: Option<String>,
    ) -> Result<(), AppError> {
        if self.project_id.is_empty() {
            log::warn!("Firebase project_id not configured, skipping FCM notification");
            return Ok(());
        }
        if device_token.is_empty() {
            log::warn!("Device token is empty, skipping FCM notification");
            return Ok(());
        }

        let click_action = default_deep_link.clone().unwrap_or_else(|| {
            data.get("default_deep_link")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string())
                .unwrap_or_else(|| "kudicall://call".to_string())
        });

        self.send_call_notification_v1(
            device_token,
            title,
            body,
            data,
            click_action,
            accept_deep_link,
            end_deep_link,
        )
        .await
    }

    /// Send a standard display notification via FCM HTTP v1 API.
    async fn send_notification_v1(
        &self,
        device_token: &str,
        title: &str,
        body: &str,
        data: Option<serde_json::Value>,
    ) -> Result<(), AppError> {
        log::info!("Getting OAuth access token for FCM notification");
        let access_token = self.get_access_token().await?;

        let message = FCMV1Message {
            message: FCMV1MessagePayload {
                token: device_token.to_string(),
                // Display notification — notification block is present.
                notification: Some(FCMV1Notification {
                    title: title.to_string(),
                    body: body.to_string(),
                }),
                data,
                android: Some(FCMV1Android {
                    priority: "high".to_string(),
                    notification: None,
                }),
                apns: Some(FCMV1Apns {
                    headers: FCMV1ApnsHeaders {
                        apns_priority: "10".to_string(),
                    },
                    payload: FCMV1ApnsPayload {
                        aps: FCMV1Aps {
                            sound: Some("default".to_string()),
                            category: None,
                            badge: None,
                            content_available: None,
                        },
                    },
                }),
            },
        };

        self.post_fcm_message(&message, device_token).await
    }

    /// Send a call notification via FCM HTTP v1 API with deep links.
    async fn send_call_notification_v1(
        &self,
        device_token: &str,
        title: &str,
        body: &str,
        data: serde_json::Value,
        click_action: String,
        _accept_deep_link: Option<String>,
        _end_deep_link: Option<String>,
    ) -> Result<(), AppError> {
        log::info!("Getting OAuth access token for FCM call notification");
        let access_token = self.get_access_token().await?;

        // FIX: Data-only payload — no root `notification` block (and therefore
        // no `android.notification` either, since that sub-object only applies
        // to display notifications). A display notification routes through the
        // system tray; a pure data message wakes the app so the Android Telecom
        // layer can show the full-screen native incoming-call UI instead.
        let mut call_data = data;
        call_data["title"] = serde_json::json!(title);
        call_data["body"] = serde_json::json!(body);
        call_data["click_action"] = serde_json::json!(click_action);

        let message = FCMV1Message {
            message: FCMV1MessagePayload {
                token: device_token.to_string(),
                notification: None,
                data: Some(call_data),
                android: Some(FCMV1Android {
                    priority: "high".to_string(),
                    notification: None,
                }),
                apns: Some(FCMV1Apns {
                    headers: FCMV1ApnsHeaders {
                        apns_priority: "10".to_string(),
                    },
                    payload: FCMV1ApnsPayload {
                        aps: FCMV1Aps {
                            sound: Some("default".to_string()),
                            category: Some("INCOMING_CALL".to_string()),
                            badge: None,
                            content_available: Some(1),
                        },
                    },
                }),
            },
        };

        log::info!(
            "Sending FCM call notification (data-only, click_action: {})",
            click_action
        );

        self.post_fcm_message(&message, device_token).await
    }

    /// Send a silent data-only push notification (background wake-up).
    ///
    /// # Key fixes
    /// - `notification` block is **omitted** — its presence causes FCM/APNs to
    ///   deliver the message as a display notification rather than waking the app
    ///   silently.
    /// - `sound` is **omitted** — an empty string is invalid for APNs.
    /// - APNs priority is 5 (required for background pushes; priority 10 is
    ///   reserved for user-visible notifications and VoIP).
    pub async fn send_silent_data_push(
        &self,
        device_token: &str,
        data: serde_json::Value,
    ) -> Result<(), AppError> {
        if self.project_id.is_empty() {
            log::warn!("Firebase project_id not configured, skipping silent FCM push");
            return Err(AppError::ConfigurationError(
                "Firebase not configured".to_string(),
            ));
        }

        log::info!(
            "[FCM] Sending silent data push → token {}...",
            &device_token[..device_token.len().min(8)]
        );

        let message = FCMV1Message {
            message: FCMV1MessagePayload {
                token: device_token.to_string(),
                // FIX: No notification block for silent/data-only push.
                // A notification block — even with empty strings — causes FCM to
                // route the message as a display notification, preventing silent
                // background delivery.
                notification: None,
                data: Some(data.clone()),
                android: Some(FCMV1Android {
                    priority: "high".to_string(),
                    notification: None,
                }),
                apns: Some(FCMV1Apns {
                    headers: FCMV1ApnsHeaders {
                        // FIX: Priority 5 for background pushes — priority 10
                        // is only valid for user-visible (alert) notifications.
                        apns_priority: "5".to_string(),
                    },
                    payload: FCMV1ApnsPayload {
                        aps: FCMV1Aps {
                            // FIX: sound omitted entirely (None) for silent push.
                            // An empty string is invalid for APNs.
                            sound: None,
                            category: None,
                            badge: None,
                            content_available: Some(1),
                        },
                    },
                }),
            },
        };

        log::debug!("[FCM] Silent push data: {:?}", data);
        self.post_fcm_message(&message, device_token).await?;

        log::info!(
            "[FCM] ✅ Silent data push sent successfully → token {}...",
            &device_token[..device_token.len().min(8)]
        );
        Ok(())
    }

    /// Internal helper — POST a serialised FCM v1 message and handle errors.
    async fn post_fcm_message(
        &self,
        message: &FCMV1Message,
        device_token: &str,
    ) -> Result<(), AppError> {
        let access_token = self.get_access_token().await?;

        let client = reqwest::Client::new();
        let url = format!(
            "https://fcm.googleapis.com/v1/projects/{}/messages:send",
            self.project_id
        );

        log::info!(
            "POST FCM v1 → project: {}, token: {}...",
            self.project_id,
            &device_token[..device_token.len().min(20)]
        );

        let response = client
            .post(&url)
            .header("Authorization", format!("Bearer {}", access_token))
            .header("Content-Type", "application/json")
            .json(message)
            .send()
            .await
            .map_err(|e| {
                AppError::InternalServerError(format!("FCM v1 API request failed: {}", e))
            })?;

        let status = response.status();
        let response_text = response.text().await.unwrap_or_default();

        if !status.is_success() {
            log::error!("FCM HTTP v1 API error: {} - {}", status, response_text);

            let error_msg = if status == 401 {
                if response_text.contains("THIRD_PARTY_AUTH_ERROR")
                    || response_text.contains("APNS")
                    || response_text.contains("Web Push")
                {
                    format!(
                        "FCM 401 THIRD_PARTY_AUTH_ERROR — APNS credentials may not be configured \
                         in Firebase Console (Project Settings > Cloud Messaging > Apple app). \
                         Token (first 20): {}... Response: {}",
                        &device_token[..device_token.len().min(20)],
                        response_text
                    )
                } else {
                    format!(
                        "FCM 401 Unauthorized — verify FIREBASE_ACCESS_TOKEN or service account. \
                         Response: {}",
                        response_text
                    )
                }
            } else if status == 404 {
                if response_text.contains("UNREGISTERED") {
                    // FCM returns 404+UNREGISTERED when the device token is stale —
                    // app was uninstalled, reinstalled, or token rotated without re-registering.
                    // The device must re-open the app so it sends a fresh token to
                    // POST /user/push-tokens or POST /user/device-token.
                    format!(
                        "FCM token UNREGISTERED (stale) for token {}... — \
                         device must re-open the app to refresh its FCM token",
                        &device_token[..device_token.len().min(20)]
                    )
                } else {
                    format!(
                        "FCM 404 — project '{}' not found or Cloud Messaging API not enabled. \
                         Response: {}",
                        self.project_id, response_text
                    )
                }
            } else {
                format!("FCM HTTP v1 API error: {} - {}", status, response_text)
            };

            return Err(AppError::InternalServerError(error_msg));
        }

        if let Ok(fcm_response) = serde_json::from_str::<FCMV1Response>(&response_text) {
            if let Some(name) = fcm_response.name {
                log::info!("FCM message sent successfully. Message name: {}", name);
            }
        }

        Ok(())
    }

    /// Send notifications to multiple devices (HTTP v1 — one request per device).
    pub async fn send_to_multiple_devices(
        &self,
        device_tokens: Vec<String>,
        title: &str,
        body: &str,
        data: Option<serde_json::Value>,
    ) -> Result<(), AppError> {
        if device_tokens.is_empty() {
            return Ok(());
        }
        if self.project_id.is_empty() {
            log::warn!("Firebase project_id not configured, skipping batch FCM notifications");
            return Ok(());
        }

        log::info!(
            "Sending notifications to {} devices (HTTP v1)",
            device_tokens.len()
        );

        let mut success_count = 0usize;
        let mut failure_count = 0usize;

        for device_token in device_tokens {
            match self
                .send_notification_v1(&device_token, title, body, data.clone())
                .await
            {
                Ok(()) => success_count += 1,
                Err(e) => {
                    failure_count += 1;
                    log::warn!("Failed to notify device {}: {}", device_token, e);
                }
            }
        }

        log::info!(
            "Batch notification complete: {} ok, {} failed",
            success_count,
            failure_count
        );
        Ok(())
    }

    /// Upload a file to Firebase Storage and return its public URL.
    pub async fn upload_to_storage(
        &self,
        file_name: &str,
        data: bytes::Bytes,
        content_type: &str,
        path: &str,
    ) -> Result<String, AppError> {
        let access_token = self.get_access_token().await?;

        let full_path = if path.is_empty() {
            file_name.to_string()
        } else {
            format!("{}/{}", path.trim_matches('/'), file_name)
        };
        let encoded_path = urlencoding::encode(&full_path);

        let client = reqwest::Client::new();
        let url = format!(
            "https://storage.googleapis.com/upload/storage/v1/b/{}/o\
             ?uploadType=media&name={}",
            self.storage_bucket, encoded_path
        );

        log::info!(
            "Uploading to Firebase Storage: {}/{}",
            self.storage_bucket,
            full_path
        );

        let response = client
            .post(&url)
            .header("Authorization", format!("Bearer {}", access_token))
            .header("Content-Type", content_type)
            .body(data)
            .send()
            .await
            .map_err(|e| {
                AppError::InternalServerError(format!("Firebase Storage upload failed: {}", e))
            })?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response.text().await.unwrap_or_default();
            log::error!("Firebase Storage error: {} - {}", status, error_text);
            return Err(AppError::InternalServerError(format!(
                "Firebase Storage error: {} - {}",
                status, error_text
            )));
        }

        let public_url = format!(
            "https://firebasestorage.googleapis.com/v0/b/{}/o/{}?alt=media",
            self.storage_bucket, encoded_path
        );

        log::info!("Uploaded to Firebase Storage: {}", public_url);
        Ok(public_url)
    }

    /// Delete a file from Firebase Storage.
    pub async fn delete_from_storage(&self, file_path: &str) -> Result<(), AppError> {
        let access_token = self.get_access_token().await?;
        let encoded_path = urlencoding::encode(file_path.trim_matches('/'));

        let client = reqwest::Client::new();
        let url = format!(
            "https://storage.googleapis.com/storage/v1/b/{}/o/{}",
            self.storage_bucket, encoded_path
        );

        log::info!(
            "Deleting from Firebase Storage: {}/{}",
            self.storage_bucket,
            file_path
        );

        let response = client
            .delete(&url)
            .header("Authorization", format!("Bearer {}", access_token))
            .send()
            .await
            .map_err(|e| {
                AppError::InternalServerError(format!("Firebase Storage deletion failed: {}", e))
            })?;

        if !response.status().is_success() {
            let status = response.status();
            let error_text = response.text().await.unwrap_or_default();

            if status == reqwest::StatusCode::NOT_FOUND {
                log::warn!("File not found in Firebase Storage: {}", file_path);
                return Ok(());
            }

            log::error!("Firebase Storage deletion error: {} - {}", status, error_text);
            return Err(AppError::InternalServerError(format!(
                "Firebase Storage deletion error: {} - {}",
                status, error_text
            )));
        }

        log::info!("Deleted from Firebase Storage: {}", file_path);
        Ok(())
    }

    /// Generate a V4 signed URL for direct client upload to Firebase Storage.
    pub async fn generate_signed_upload_url(
        &self,
        file_path: &str,
        content_type: &str,
    ) -> Result<String, AppError> {
        let account = self.service_account.as_ref().ok_or_else(|| {
            AppError::ConfigurationError("Service account required for signing URLs".to_string())
        })?;

        let now = Utc::now();
        let timestamp = now.format("%Y%m%dT%H%M%SZ").to_string();
        let datestamp = now.format("%Y%m%d").to_string();
        let expiration = 3600u64;

        let path = file_path.trim_start_matches('/');
        let host = "storage.googleapis.com";

        let encoded_path: String = path
            .split('/')
            .map(|segment| urlencoding::encode(segment).to_string())
            .collect::<Vec<_>>()
            .join("/");

        let canonical_uri = format!("/{}/{}", self.storage_bucket, encoded_path);
        let credential_scope = format!("{}/auto/storage/goog4_request", datestamp);
        let canonical_querystring = format!(
            "X-Goog-Algorithm=GOOG4-RSA-SHA256\
             &X-Goog-Credential={}%2F{}\
             &X-Goog-Date={}\
             &X-Goog-Expires={}\
             &X-Goog-SignedHeaders=content-type%3Bhost",
            urlencoding::encode(&account.client_email),
            urlencoding::encode(&credential_scope),
            timestamp,
            expiration
        );

        let canonical_headers = format!("content-type:{}\nhost:{}\n", content_type, host);
        let signed_headers = "content-type;host";
        let payload_hash = "UNSIGNED-PAYLOAD";

        let canonical_request = format!(
            "PUT\n{}\n{}\n{}\n{}\n{}",
            canonical_uri,
            canonical_querystring,
            canonical_headers,
            signed_headers,
            payload_hash
        );

        let mut hasher = Sha256::new();
        hasher.update(canonical_request.as_bytes());
        let canonical_request_hash = hex::encode(hasher.finalize());

        let string_to_sign = format!(
            "GOOG4-RSA-SHA256\n{}\n{}\n{}",
            timestamp, credential_scope, canonical_request_hash
        );

        let private_key_pem = account.private_key.replace("\\n", "\n");
        let priv_key = RsaPrivateKey::from_pkcs8_pem(&private_key_pem).map_err(|e| {
            AppError::InternalServerError(format!(
                "Failed to parse private key for signing: {}",
                e
            ))
        })?;

        let mut hasher = Sha256::new();
        hasher.update(string_to_sign.as_bytes());
        let hashed = hasher.finalize();

        let signature = priv_key
            .sign(Pkcs1v15Sign::new::<Sha256>(), &hashed)
            .map_err(|e| AppError::InternalServerError(format!("Signing failed: {}", e)))?;

        let encoded_signature = hex::encode(signature);

        let signed_url = format!(
            "https://{}{}?{}&X-Goog-Signature={}",
            host, canonical_uri, canonical_querystring, encoded_signature
        );

        log::info!("Generated signed upload URL for path: {}", path);
        Ok(signed_url)
    }

    /// List buckets for the project (diagnostic helper).
    pub async fn list_buckets(&self) -> Result<Vec<String>, AppError> {
        let access_token = self.get_access_token().await?;
        let client = reqwest::Client::new();
        let url = format!(
            "https://storage.googleapis.com/storage/v1/b?project={}",
            self.project_id
        );

        let response = client
            .get(&url)
            .header("Authorization", format!("Bearer {}", access_token))
            .send()
            .await
            .map_err(|e| {
                AppError::InternalServerError(format!("Failed to list buckets: {}", e))
            })?;

        let status = response.status();
        let body_text = response.text().await.map_err(|e| {
            AppError::InternalServerError(format!(
                "Failed to read list buckets response body: {}",
                e
            ))
        })?;

        if !status.is_success() {
            return Err(AppError::InternalServerError(format!(
                "List buckets error: {} - {}",
                status, body_text
            )));
        }

        #[derive(Deserialize)]
        struct BucketList {
            items: Option<Vec<Bucket>>,
        }
        #[derive(Deserialize)]
        struct Bucket {
            id: String,
        }

        let list: BucketList = serde_json::from_str(&body_text).map_err(|e| {
            AppError::SerializationError(format!("Failed to parse bucket list: {}", e))
        })?;

        Ok(list
            .items
            .unwrap_or_default()
            .into_iter()
            .map(|b| b.id)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;

    #[tokio::test]
    #[ignore] // Integration test — requires valid credentials
    async fn test_firebase_storage_integration() {
        dotenv::dotenv().ok();
        let config = crate::config::Config::from_env();
        let service = FirebaseService::new(&config);

        let test_data = Bytes::from("Hello Firebase Storage Integration Test");
        let file_name = format!("test_{}.txt", uuid::Uuid::new_v4());
        let path = "tests/integration";
        let content_type = "text/plain";

        let url = service
            .upload_to_storage(&file_name, test_data, content_type, path)
            .await
            .expect("Upload failed");
        println!("Uploaded URL: {}", url);
        assert!(url.contains(&service.storage_bucket));

        let full_path = format!("{}/{}", path, file_name);
        service
            .delete_from_storage(&full_path)
            .await
            .expect("Deletion failed");
    }

    #[tokio::test]
    #[ignore]
    async fn test_list_buckets() {
        dotenv::dotenv().ok();
        let config = crate::config::Config::from_env();
        let service = FirebaseService::new(&config);
        match service.list_buckets().await {
            Ok(buckets) => println!("Buckets for {}: {:?}", service.project_id, buckets),
            Err(e) => println!("Error: {:?}", e),
        }
    }

    #[tokio::test]
    #[ignore]
    async fn test_generate_signed_url() {
        dotenv::dotenv().ok();
        let config = crate::config::Config::from_env();
        let service = FirebaseService::new(&config);

        let path = format!("tests/integration/test_{}.jpg", uuid::Uuid::new_v4());
        let content_type = "image/jpeg";

        match service.generate_signed_upload_url(&path, content_type).await {
            Ok(url) => {
                println!("Signed URL: {}", url);
                assert!(url.contains("storage.googleapis.com"));
                assert!(url.contains("X-Goog-Signature="));

                let client = reqwest::Client::new();
                let response = client
                    .put(&url)
                    .header("Content-Type", content_type)
                    .body(vec![0u8; 100])
                    .send()
                    .await
                    .expect("PUT failed");

                assert!(
                    response.status().is_success(),
                    "Upload status: {}",
                    response.status()
                );
                service
                    .delete_from_storage(&path)
                    .await
                    .expect("Cleanup failed");
            }
            Err(e) => panic!("Signed URL error: {:?}", e),
        }
    }
}
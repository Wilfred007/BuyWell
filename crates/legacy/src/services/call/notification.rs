// use crate::config::Config;
// use crate::db::DbPool;
// use crate::models::call::CallNotificationData;
// use crate::services::{ApnsService, FirebaseService};
// use log::{info, warn};
// use redis::Client as RedisClient;
// use serde_json::json;
// use sqlx::Row;
// use std::sync::Arc;
// use uuid::Uuid;

// /// Service for handling call notifications (WebSocket and Firebase)
// #[derive(Clone)]
// pub struct CallNotificationService {
//     db_pool: DbPool,
//     redis: Arc<RedisClient>,
//     config: Arc<Config>,
// }

// impl CallNotificationService {
//     pub fn new(db_pool: DbPool, redis: Arc<RedisClient>, config: Arc<Config>) -> Self {
//         Self {
//             db_pool,
//             redis,
//             config,
//         }
//     }

//     /// Create and send Firebase notification for an incoming call
//     pub async fn send_firebase_call_notification(&self, data: &CallNotificationData) {
//         info!("🔔 send_firebase_call_notification called for callee: {}", data.callee_id);
//         let callee_uuid = match Uuid::parse_str(&data.callee_id) {
//             Ok(uuid) => uuid,
//             Err(e) => {
//                 warn!(
//                     "Failed to parse callee_id {} as UUID: {}",
//                     data.callee_id, e
//                 );
//                 return;
//             }
//         };

//         // Fetch call_uuid from database if not provided
//         let call_uuid = if data.call_uuid.is_some() {
//             data.call_uuid.clone()
//         } else {
//             // Try to fetch from database using channel_id and callee_id
//             match sqlx::query_scalar::<_, Uuid>(
//                 "SELECT id FROM calls WHERE channel_id = $1 AND callee_id = $2 LIMIT 1",
//             )
//             .bind(&data.channel_id)
//             .bind(&data.callee_id)
//             .fetch_optional(&self.db_pool)
//             .await
//             {
//                 Ok(Some(uuid)) => Some(uuid.to_string()),
//                 Ok(None) => {
//                     // Fallback: try with just channel_id (for backward compatibility)
//                     match sqlx::query_scalar::<_, Uuid>(
//                         "SELECT id FROM calls WHERE channel_id = $1 LIMIT 1",
//                     )
//                     .bind(&data.channel_id)
//                     .fetch_optional(&self.db_pool)
//                     .await
//                     {
//                         Ok(Some(uuid)) => Some(uuid.to_string()),
//                         _ => None,
//                     }
//                 }
//                 Err(e) => {
//                     warn!(
//                         "Failed to fetch call_uuid for channel_id {}: {}",
//                         data.channel_id, e
//                     );
//                     None
//                 }
//             }
//         };

//         // Query ALL devices for this user (supports multiple devices per user)
//         let devices_result = sqlx::query(
//             r#"
//             SELECT voip_token, fcm_token, platform
//             FROM user_devices
//             WHERE user_id = $1
//             ORDER BY updated_at DESC
//             "#,
//         )
//         .bind(callee_uuid)
//         .fetch_all(&self.db_pool)
//         .await;

//         let (voip_tokens, fcm_tokens, fallback_fcm) = match devices_result {
//             Ok(rows) if !rows.is_empty() => {
//                 let mut voip_list = Vec::new();
//                 let mut fcm_list = Vec::new();
                
//                 for row in rows {
//                     if let Ok(Some(voip)) = row.try_get::<Option<String>, _>("voip_token") {
//                         if !voip.trim().is_empty() {
//                             voip_list.push(voip);
//                         }
//                     }
//                     if let Ok(Some(fcm)) = row.try_get::<Option<String>, _>("fcm_token") {
//                         if !fcm.trim().is_empty() {
//                             fcm_list.push(fcm);
//                         }
//                     }
//                 }
                
//                 info!(
//                     "🔍 Found {} VoIP token(s) and {} FCM token(s) for user {}",
//                     voip_list.len(),
//                     fcm_list.len(),
//                     data.callee_id
//                 );
                
//                 (voip_list, fcm_list, None)
//             }
//             Ok(_) | Err(_) => {
//                 // No devices found, fallback to users.device_token for FCM
//                 let fallback_token: Option<String> = sqlx::query_scalar(
//                     "SELECT device_token FROM users WHERE id = $1 AND device_token IS NOT NULL",
//                 )
//                 .bind(callee_uuid)
//                 .fetch_optional(&self.db_pool)
//                 .await
//                 .unwrap_or(None);

//                 (Vec::new(), Vec::new(), fallback_token)
//             }
//         };

//         // If we still don't have any FCM tokens, fall back to users.device_token
//         let mut fcm_token = if fcm_tokens.is_empty() {
//             fallback_fcm
//         } else {
//             None
//         };

//         if fcm_tokens.is_empty() && fcm_token.is_none() {
//             match sqlx::query_scalar::<_, Option<String>>(
//                 "SELECT device_token FROM users WHERE id = $1 AND device_token IS NOT NULL",
//             )
//             .bind(callee_uuid)
//             .fetch_optional(&self.db_pool)
//             .await
//             {
//                 Ok(Some(Some(token))) if !token.trim().is_empty() => {
//                     fcm_token = Some(token);
//                 }
//                 Ok(_) => {
//                     // No fallback device token found; keep existing values
//                 }
//                 Err(e) => {
//                     warn!(
//                         "Failed to fetch fallback device_token for user {}: {}",
//                         data.callee_id, e
//                     );
//                 }
//             }
//         }

//         // Determine caller name for push notifications
//         let caller_display_name = data
//             .caller_full_name
//             .clone()
//             .or(data.caller_name.clone())
//             .unwrap_or_else(|| "Someone".to_string());

//         // Generate LiveKit token for the callee to join immediately
//         let token = crate::utils::livekit::LiveKitTokenService::create_token(
//             &self.config.direct_call.livekit_api_key,
//             &self.config.direct_call.livekit_api_secret,
//             &data.callee_id,
//             &data.channel_id,
//             Some(3600), // 1 hour TTL
//         ).ok();

//         // Send iOS VoIP push to ALL registered iOS devices
//         if !voip_tokens.is_empty() {
//             info!("Sending VoIP push to {} iOS device(s) for user {}", voip_tokens.len(), data.callee_id);
            
//             // Build deep links for VoIP push
//             let token_param = if let Some(ref t) = token { format!("?token={}", t) } else { "".to_string() };
//             let accept_deep_link = format!("kudicall://call/accept/{}{}", data.channel_id, token_param);
//             let end_deep_link = format!("kudicall://call/end/{}", data.channel_id);
//             let default_deep_link = format!("kudicall://call/{}{}", data.channel_id, token_param);

//             for (idx, voip_token) in voip_tokens.iter().enumerate() {
//                 // Warn if token looks like a placeholder
//                 let looks_like_placeholder = voip_token.to_lowercase().contains("placeholder")
//                     || voip_token.to_lowercase().contains("test")
//                     || voip_token.len() < 32;
//                 if looks_like_placeholder {
//                     warn!(
//                         "⚠️  VoIP token #{} for user {} looks like a placeholder/test value",
//                         idx + 1, data.callee_id
//                     );
//                 }

//                 info!(
//                     "Sending VoIP push #{}/{} to device token: {}...",
//                     idx + 1,
//                     voip_tokens.len(),
//                     &voip_token[..20.min(voip_token.len())]
//                 );

//                 self.send_ios_voip_notification(
//                     voip_token,
//                     &caller_display_name,
//                     &data.channel_id,
//                     &data.call_type,
//                     &data.callee_id,
//                     &data.caller_id,
//                     data.caller_name.as_deref(),
//                     data.caller_full_name.as_deref(),
//                     data.caller_profile_image_url.as_deref(),
//                     data.call_request.as_deref(),
//                     call_uuid.as_deref(),
//                     data.call_ui_type.as_deref().unwrap_or("store"),
//                     data.questionnaire.as_ref().map(|q| q.intent_type.as_str()),
//                     data.questionnaire.as_ref().map(|q| q.request_description.as_str()),
//                     data.questionnaire.as_ref().map(|q| q.urgency_level.as_str()),
//                     data.questionnaire.as_ref().map(|q| q.is_one_time),
//                     data.questionnaire.as_ref().map(|q| q.location_type.as_str()),
//                     data.questionnaire.as_ref().map(|q| q.frequency_type.as_str()),
//                     data.questionnaire.as_ref().and_then(|q| q.call_request_images.as_ref()),
//                     Some(&accept_deep_link),
//                     Some(&end_deep_link),
//                     Some(&default_deep_link),
//                     token.as_deref(),
//                 )
//                 .await;
//             }
//         }

//         // Send Android FCM notification to ALL registered Android devices
//         let mut all_fcm_tokens = fcm_tokens.clone();
//         if let Some(fallback) = fcm_token {
//             all_fcm_tokens.push(fallback);
//         }

//         if !all_fcm_tokens.is_empty() {
//             info!("📱 Skipping FCM push (temporarily disabled for iOS VoIP testing)");
//             // Uncomment below to re-enable FCM
//             /*
//             info!("Sending FCM push to {} Android device(s) for user {}", all_fcm_tokens.len(), data.callee_id);
            
//             for (idx, fcm_token_str) in all_fcm_tokens.iter().enumerate() {
//                 info!(
//                     "Sending FCM push #{}/{} to device token: {}...",
//                     idx + 1,
//                     all_fcm_tokens.len(),
//                     &fcm_token_str[..20.min(fcm_token_str.len())]
//                 );

//                 self.send_android_fcm_notification(
//                     fcm_token_str,
//                     data,
//                     &caller_display_name,
//                     call_uuid.as_deref(),
//                     token.as_deref(),
//                 )
//                 .await;
//             }
//             */
//         }
//     }

//     /// Send iOS VoIP push notification
//     async fn send_ios_voip_notification(
//         &self,
//         token: &str,
//         caller_name: &str,
//         channel_id: &str,
//         call_type: &str,
//         callee_id: &str,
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
//     ) {
//         match ApnsService::new(&self.config) {
//             Ok(apns_service) => {
//                 if let Err(e) = apns_service
//                     .send_voip_push(
//                         token,
//                         caller_name,
//                         channel_id,
//                         call_type,
//                         caller_id,
//                         caller_name_opt,
//                         caller_full_name_opt,
//                         caller_profile_image_url_opt,
//                         call_request_opt,
//                         call_uuid_opt,
//                         call_ui_type,
//                         intent_type,
//                         request_description,
//                         urgency_level,
//                         is_one_time,
//                         location_type,
//                         frequency_type,
//                         call_request_images,
//                         accept_deep_link,
//                         end_deep_link,
//                         default_deep_link,
//                         livekit_token,
//                     )
//                     .await
//                 {
//                     warn!(
//                         "Failed to send VoIP push to iOS device for user {}: {}",
//                         callee_id, e
//                     );
//                 } else {
//                     info!(
//                         "Sent VoIP push to iOS device for user: {}, channel: {}",
//                         callee_id, channel_id
//                     );
//                 }
//             }
//             Err(e) => {
//                 warn!("Failed to initialize APNs service: {}", e);
//             }
//         }
//     }

//     /// Send Android FCM notification
//     async fn send_android_fcm_notification(
//         &self,
//         token: &str,
//         data: &CallNotificationData,
//         caller_display_name: &str,
//         call_uuid: Option<&str>,
//         livekit_token: Option<&str>,
//     ) {
//         let firebase_service = FirebaseService::new(&self.config);

//         // Build FCM data payload
//         let mut fcm_data = json!({
//             "type": "INCOMING_CALL",
//             "channel_id": data.channel_id,
//             "caller_name": caller_display_name,
//             "call_type": data.call_type,
//             "caller_id": data.caller_id,
//             "fullScreenIntent": "true",
//             "importance": "high",
//             "native_call_ui": "true",
//             "call_ui_type": data.call_ui_type.as_deref().unwrap_or("store"),
//         });

//         if let Some(ref name) = data.caller_name {
//             fcm_data["caller_name"] = json!(name);
//         }
//         if let Some(ref full_name) = data.caller_full_name {
//             fcm_data["caller_full_name"] = json!(full_name);
//         }
//         if let Some(ref profile_url) = data.caller_profile_image_url {
//             fcm_data["caller_profile_image_url"] = json!(profile_url);
//         }
//         if let Some(ref request) = data.call_request {
//             fcm_data["call_request"] = json!(request);
//         }
//         if let Some(ref store_id) = data.store_id {
//             fcm_data["store_id"] = json!(store_id);
//         }
//         if let Some(uuid) = call_uuid {
//             fcm_data["call_uuid"] = json!(uuid);
//         }
//         if let Some(t) = livekit_token {
//             fcm_data["token"] = json!(t);
//         }

//         // Add questionnaire data if present
//         if let Some(ref q) = data.questionnaire {
//             fcm_data["intent_type"] = json!(q.intent_type);
//             fcm_data["request_description"] = json!(q.request_description);
//             fcm_data["urgency_level"] = json!(q.urgency_level);
//             fcm_data["is_one_time"] = json!(q.is_one_time);
//             fcm_data["location_type"] = json!(q.location_type);
//             fcm_data["frequency_type"] = json!(q.frequency_type);
//             if let Some(ref images) = q.call_request_images {
//                 fcm_data["call_request_images"] = json!(images);
//             }
//         }

//         // Build deep links
//         let token_param = if let Some(t) = livekit_token { format!("?token={}", t) } else { "".to_string() };
//         let accept_deep_link = format!("kudicall://call/accept/{}{}", data.channel_id, token_param);
//         let end_deep_link = format!("kudicall://call/end/{}", data.channel_id);
//         let default_deep_link = format!("kudicall://call/{}{}", data.channel_id, token_param);

//         // Send high-priority FCM call notification
//         info!("🤖 Attempting to send FCM push to Android device for user: {}", data.callee_id);
//         match firebase_service
//             .send_call_notification(
//                 token,
//                 "Incoming Call",
//                 &format!("{} is calling", caller_display_name),
//                 fcm_data,
//                 Some(accept_deep_link),
//                 Some(end_deep_link),
//                 Some(default_deep_link),
//             )
//             .await
//         {
//             Ok(_) => {
//                 info!(
//                     "✅ Sent FCM call notification to Android device for user: {}, channel: {}",
//                     data.callee_id, data.channel_id
//                 );
//             }
//             Err(e) => {
//                 warn!(
//                     "⚠️  FCM push failed for Android device (user {}): {}. \
//                     This is expected if Firebase project doesn't have Android app configured. \
//                     iOS VoIP pushes are unaffected.",
//                     data.callee_id, e
//                 );
//             }
//         }
//     }

//     /// Send a "missed call" push notification to callees who never answered.
//     ///
//     /// This is a standard (non-VoIP) notification — it appears in the device's
//     /// notification centre rather than triggering the CallKit full-screen UI.
//     ///
//     /// For Android: uses the FCM token stored in `user_devices`.
//     /// For iOS:     uses `users.device_token` if the app also registers a Firebase
//     ///              token for regular pushes (common pattern). If not present the
//     ///              notification is skipped and a log line is emitted — the iOS team
//     ///              can add standard APNs alert support once they store a regular
//     ///              APNs token in `user_devices.apns_token`.
//     pub async fn send_missed_call_notification(
//         &self,
//         caller_id: &str,
//         callee_ids: &[String],
//         channel_id: &str,
//     ) {
//         if callee_ids.is_empty() {
//             return;
//         }

//         // Resolve caller display name
//         let caller_name: String = match Uuid::parse_str(caller_id) {
//             Ok(uid) => {
//                 sqlx::query_scalar::<_, Option<String>>(
//                     "SELECT COALESCE(NULLIF(TRIM(first_name || ' ' || last_name), ''), phone_number) FROM users WHERE id = $1",
//                 )
//                 .bind(uid)
//                 .fetch_optional(&self.db_pool)
//                 .await
//                 .unwrap_or(None)
//                 .flatten()
//                 .unwrap_or_else(|| "Someone".to_string())
//             }
//             Err(_) => "Someone".to_string(),
//         };

//         let title = "Missed call";
//         let body = format!("You missed a call from {}", caller_name);

//         let firebase_service = FirebaseService::new(&self.config);

//         for callee_id in callee_ids {
//             let callee_uuid = match Uuid::parse_str(callee_id) {
//                 Ok(u) => u,
//                 Err(_) => {
//                     warn!("send_missed_call_notification: invalid callee_id {}", callee_id);
//                     continue;
//                 }
//             };

//             // Look up device info
//             let device_row = sqlx::query(
//                 r#"
//                 SELECT fcm_token, platform
//                 FROM user_devices
//                 WHERE user_id = $1
//                 ORDER BY updated_at DESC
//                 LIMIT 1
//                 "#,
//             )
//             .bind(callee_uuid)
//             .fetch_optional(&self.db_pool)
//             .await;

//             let (fcm_token, platform): (Option<String>, Option<String>) = match device_row {
//                 Ok(Some(row)) => (
//                     row.try_get("fcm_token").ok().flatten(),
//                     row.try_get("platform").ok(),
//                 ),
//                 _ => (None, None),
//             };

//             // Build notification data payload
//             let data = json!({
//                 "type": "MISSED_CALL",
//                 "channel_id": channel_id,
//                 "caller_id": caller_id,
//                 "caller_name": caller_name,
//             });

//             match platform.as_deref() {
//                 Some("android") => {
//                     if let Some(ref token) = fcm_token.filter(|t| !t.trim().is_empty()) {
//                         match firebase_service
//                             .send_notification(token, title, &body, Some(data))
//                             .await
//                         {
//                             Ok(_) => info!(
//                                 "Sent missed call notification (Android FCM) to user {} channel {}",
//                                 callee_id, channel_id
//                             ),
//                             Err(e) => warn!(
//                                 "Failed to send missed call FCM to user {}: {}",
//                                 callee_id, e
//                             ),
//                         }
//                     } else {
//                         warn!(
//                             "No FCM token for Android user {} — missed call notification skipped",
//                             callee_id
//                         );
//                     }
//                 }
//                 Some("ios") => {
//                     // Try users.device_token as a Firebase/FCM token for iOS
//                     // (works when the iOS app also registers with Firebase for regular pushes).
//                     let ios_fcm_token: Option<String> = sqlx::query_scalar(
//                         "SELECT device_token FROM users WHERE id = $1 AND device_token IS NOT NULL",
//                     )
//                     .bind(callee_uuid)
//                     .fetch_optional(&self.db_pool)
//                     .await
//                     .unwrap_or(None);

//                     if let Some(ref token) = ios_fcm_token.filter(|t| !t.trim().is_empty()) {
//                         match firebase_service
//                             .send_notification(token, title, &body, Some(data))
//                             .await
//                         {
//                             Ok(_) => info!(
//                                 "Sent missed call notification (iOS FCM fallback) to user {} channel {}",
//                                 callee_id, channel_id
//                             ),
//                             Err(e) => warn!(
//                                 "Failed to send missed call FCM (iOS fallback) to user {}: {}",
//                                 callee_id, e
//                             ),
//                         }
//                     } else {
//                         info!(
//                             "No FCM token for iOS user {} — missed call notification skipped \
//                              (iOS app needs to also register a Firebase token via POST /user/device-token)",
//                             callee_id
//                         );
//                     }
//                 }
//                 _ => {
//                     // Unknown platform — try users.device_token as best-effort fallback
//                     let fallback: Option<String> = sqlx::query_scalar(
//                         "SELECT device_token FROM users WHERE id = $1 AND device_token IS NOT NULL",
//                     )
//                     .bind(callee_uuid)
//                     .fetch_optional(&self.db_pool)
//                     .await
//                     .unwrap_or(None);

//                     if let Some(ref token) = fallback.filter(|t| !t.trim().is_empty()) {
//                         match firebase_service
//                             .send_notification(token, title, &body, Some(data))
//                             .await
//                         {
//                             Ok(_) => info!(
//                                 "Sent missed call notification (fallback FCM) to user {} channel {}",
//                                 callee_id, channel_id
//                             ),
//                             Err(e) => warn!(
//                                 "Failed to send missed call FCM (fallback) to user {}: {}",
//                                 callee_id, e
//                             ),
//                         }
//                     } else {
//                         warn!(
//                             "No device token for user {} — missed call notification skipped",
//                             callee_id
//                         );
//                     }
//                 }
//             }
//         }
//     }

//     /// Check if a user has muted calls
//     pub async fn is_user_calls_muted(&self, user_id: &str) -> bool {
//         let user_uuid = match Uuid::parse_str(user_id) {
//             Ok(uuid) => uuid,
//             Err(_) => {
//                 warn!("Invalid user_id format: {}", user_id);
//                 return false;
//             }
//         };

//         let is_muted: Option<bool> =
//             sqlx::query_scalar("SELECT calls_muted FROM call_settings WHERE user_id = $1")
//                 .bind(user_uuid)
//                 .fetch_optional(&self.db_pool)
//                 .await
//                 .unwrap_or(None);

//         is_muted.unwrap_or(false)
//     }
// }


use crate::config::Config;
use crate::db::DbPool;
use crate::models::call::CallNotificationData;
use crate::services::{ApnsService, FirebaseService};
use log::{info, warn};
use redis::Client as RedisClient;
use serde_json::json;
use sqlx::Row;
use std::sync::Arc;
use uuid::Uuid;

/// Service for handling call notifications (WebSocket and push).
///
/// # Important — construction
///
/// `ApnsService` owns a reusable HTTP/2 client and a JWT cache.  Creating a
/// fresh `ApnsService` on every notification throws both away and will exhaust
/// file descriptors under load.  Always construct this service once (e.g. in
/// your application state) and share it via `Arc`.
#[derive(Clone)]
pub struct CallNotificationService {
    db_pool: DbPool,
    redis: Arc<RedisClient>,
    config: Arc<Config>,
    // FIX: shared, reused ApnsService — one HTTP/2 connection pool and one JWT
    // cache for the lifetime of the process, instead of a new instance per push.
    apns_service: Option<Arc<ApnsService>>,
}

impl CallNotificationService {
    pub fn new(db_pool: DbPool, redis: Arc<RedisClient>, config: Arc<Config>) -> Self {
        // Build the shared ApnsService once.  If APNs config is missing we log a
        // warning and continue — FCM will still work for Android.
        let apns_service = match ApnsService::new(&config) {
            Ok(svc) => {
                info!("APNs service initialised successfully");
                Some(Arc::new(svc))
            }
            Err(e) => {
                warn!(
                    "APNs service could not be initialised (iOS VoIP push will be unavailable): {}",
                    e
                );
                None
            }
        };

        Self {
            db_pool,
            redis,
            config,
            apns_service,
        }
    }

    /// Create and send push notifications for an incoming call (APNs + FCM).
    pub async fn send_firebase_call_notification(&self, data: &CallNotificationData) {
        info!(
            "🔔 send_firebase_call_notification called for callee: {}",
            data.callee_id
        );

        let callee_uuid = match Uuid::parse_str(&data.callee_id) {
            Ok(uuid) => uuid,
            Err(e) => {
                warn!(
                    "Failed to parse callee_id {} as UUID: {}",
                    data.callee_id, e
                );
                return;
            }
        };

        // Fetch call_uuid from database if not provided.
        let call_uuid = if data.call_uuid.is_some() {
            data.call_uuid.clone()
        } else {
            match sqlx::query_scalar::<_, Uuid>(
                "SELECT id FROM calls WHERE channel_id = $1 AND callee_id = $2 LIMIT 1",
            )
            .bind(&data.channel_id)
            .bind(&data.callee_id)
            .fetch_optional(&self.db_pool)
            .await
            {
                Ok(Some(uuid)) => Some(uuid.to_string()),
                Ok(None) => {
                    // Fallback: try with just channel_id
                    match sqlx::query_scalar::<_, Uuid>(
                        "SELECT id FROM calls WHERE channel_id = $1 LIMIT 1",
                    )
                    .bind(&data.channel_id)
                    .fetch_optional(&self.db_pool)
                    .await
                    {
                        Ok(Some(uuid)) => Some(uuid.to_string()),
                        _ => None,
                    }
                }
                Err(e) => {
                    warn!(
                        "Failed to fetch call_uuid for channel_id {}: {}",
                        data.channel_id, e
                    );
                    None
                }
            }
        };

        // Query ALL devices for this user (supports multiple devices per user).
        let devices_result = sqlx::query(
            r#"
            SELECT voip_token, fcm_token, platform
            FROM user_devices
            WHERE user_id = $1
            ORDER BY updated_at DESC
            "#,
        )
        .bind(callee_uuid)
        .fetch_all(&self.db_pool)
        .await;

        let (voip_tokens, fcm_tokens, fallback_fcm) = match devices_result {
            Ok(rows) if !rows.is_empty() => {
                let mut voip_list: Vec<String> = Vec::new();
                let mut fcm_list: Vec<String> = Vec::new();

                for row in rows {
                    if let Ok(Some(voip)) = row.try_get::<Option<String>, _>("voip_token") {
                        if !voip.trim().is_empty() {
                            voip_list.push(voip);
                        }
                    }
                    if let Ok(Some(fcm)) = row.try_get::<Option<String>, _>("fcm_token") {
                        if !fcm.trim().is_empty() {
                            fcm_list.push(fcm);
                        }
                    }
                }

                info!(
                    "🔍 Found {} VoIP token(s) and {} FCM token(s) for user {}",
                    voip_list.len(),
                    fcm_list.len(),
                    data.callee_id
                );

                (voip_list, fcm_list, None)
            }
            _ => {
                // No devices found — fall back to users.device_token for FCM.
                let fallback_token: Option<String> = sqlx::query_scalar(
                    "SELECT device_token FROM users WHERE id = $1 AND device_token IS NOT NULL",
                )
                .bind(callee_uuid)
                .fetch_optional(&self.db_pool)
                .await
                .unwrap_or(None);

                (Vec::new(), Vec::new(), fallback_token)
            }
        };

        // If no FCM tokens from user_devices, fall back to users.device_token.
        let mut extra_fcm_token: Option<String> = if fcm_tokens.is_empty() {
            fallback_fcm
        } else {
            None
        };

        if fcm_tokens.is_empty() && extra_fcm_token.is_none() {
            match sqlx::query_scalar::<_, Option<String>>(
                "SELECT device_token FROM users WHERE id = $1 AND device_token IS NOT NULL",
            )
            .bind(callee_uuid)
            .fetch_optional(&self.db_pool)
            .await
            {
                Ok(Some(Some(token))) if !token.trim().is_empty() => {
                    extra_fcm_token = Some(token);
                }
                Ok(_) => {}
                Err(e) => {
                    warn!(
                        "Failed to fetch fallback device_token for user {}: {}",
                        data.callee_id, e
                    );
                }
            }
        }

        let caller_display_name = data
            .caller_full_name
            .clone()
            .or(data.caller_name.clone())
            .unwrap_or_else(|| "Someone".to_string());

        // Generate LiveKit token for the callee to join immediately on accept.
        let livekit_token = crate::utils::livekit::LiveKitTokenService::create_token(
            &self.config.direct_call.livekit_api_key,
            &self.config.direct_call.livekit_api_secret,
            &data.callee_id,
            &data.channel_id,
            Some(3600),
        )
        .ok();

        // ── iOS VoIP push ────────────────────────────────────────────────────
        if !voip_tokens.is_empty() {
            let token_param = livekit_token
                .as_deref()
                .map(|t| format!("?token={}", t))
                .unwrap_or_default();

            let accept_deep_link =
                format!("kudicall://call/accept/{}{}", data.channel_id, token_param);
            let end_deep_link = format!("kudicall://call/end/{}", data.channel_id);
            let default_deep_link =
                format!("kudicall://call/{}{}", data.channel_id, token_param);

            info!(
                "Sending VoIP push to {} iOS device(s) for user {}",
                voip_tokens.len(),
                data.callee_id
            );

            for (idx, voip_token) in voip_tokens.iter().enumerate() {
                // FIX: Stricter placeholder/test-token detection.
                // Real VoIP tokens are exactly 64 hex characters.
                let looks_like_placeholder = voip_token.len() != 64
                    || !voip_token.chars().all(|c| c.is_ascii_hexdigit())
                    || voip_token.to_lowercase().contains("placeholder")
                    || voip_token.to_lowercase().contains("test");

                if looks_like_placeholder {
                    warn!(
                        "⚠️  VoIP token #{} for user {} looks invalid (len={}, expected 64 hex chars) — skipping",
                        idx + 1,
                        data.callee_id,
                        voip_token.len()
                    );
                    continue;
                }

                info!(
                    "Sending VoIP push #{}/{} → token {}...",
                    idx + 1,
                    voip_tokens.len(),
                    &voip_token[..20]
                );

                // FIX: Use the shared ApnsService (Arc) instead of constructing
                // a new one per notification.
                self.send_ios_voip_notification(
                    voip_token,
                    &caller_display_name,
                    &data.channel_id,
                    &data.call_type,
                    &data.callee_id,
                    &data.caller_id,
                    data.caller_name.as_deref(),
                    data.caller_full_name.as_deref(),
                    data.caller_profile_image_url.as_deref(),
                    data.call_request.as_deref(),
                    call_uuid.as_deref(),
                    data.call_ui_type.as_deref().unwrap_or("store"),
                    // Use the top-level fields (populated for all call types) and fall
                    // back to questionnaire for backward compatibility.
                    data.intent_type
                        .as_deref()
                        .or_else(|| data.questionnaire.as_ref().map(|q| q.intent_type.as_str())),
                    data.request_description
                        .as_deref()
                        .or_else(|| data.questionnaire.as_ref().map(|q| q.request_description.as_str())),
                    data.questionnaire
                        .as_ref()
                        .map(|q| q.urgency_level.as_str()),
                    data.questionnaire.as_ref().map(|q| q.is_one_time),
                    data.questionnaire
                        .as_ref()
                        .and_then(|q| q.location_type.as_deref()),
                    data.questionnaire
                        .as_ref()
                        .map(|q| q.frequency_type.as_str()),
                    data.questionnaire
                        .as_ref()
                        .and_then(|q| q.call_request_images.as_ref()),
                    Some(&accept_deep_link),
                    Some(&end_deep_link),
                    Some(&default_deep_link),
                    livekit_token.as_deref(),
                    data.store_name.as_deref(),
                )
                .await;
            }
        }

        // ── Android FCM push ─────────────────────────────────────────────────
        // FIX: FCM was previously commented out entirely, leaving Android
        // devices unable to wake up for incoming calls.  It is now re-enabled.
        let mut all_fcm_tokens = fcm_tokens.clone();
        if let Some(fallback) = extra_fcm_token {
            all_fcm_tokens.push(fallback);
        }

        if !all_fcm_tokens.is_empty() {
            info!(
                "Sending FCM push to {} Android device(s) for user {}",
                all_fcm_tokens.len(),
                data.callee_id
            );

            for (idx, fcm_token_str) in all_fcm_tokens.iter().enumerate() {
                info!(
                    "Sending FCM push #{}/{} → token {}...",
                    idx + 1,
                    all_fcm_tokens.len(),
                    &fcm_token_str[..20.min(fcm_token_str.len())]
                );

                self.send_android_fcm_notification(
                    fcm_token_str,
                    data,
                    &caller_display_name,
                    call_uuid.as_deref(),
                    livekit_token.as_deref(),
                )
                .await;
            }
        }
    }

    /// Send an iOS VoIP push notification using the shared `ApnsService`.
    async fn send_ios_voip_notification(
        &self,
        token: &str,
        caller_name: &str,
        channel_id: &str,
        call_type: &str,
        callee_id: &str,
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
    ) {
        // FIX: Use the shared ApnsService (Arc) held on self.  The old code called
        // ApnsService::new() here on every notification, discarding the HTTP/2
        // connection pool and JWT cache each time.
        let apns_service = match &self.apns_service {
            Some(svc) => svc.clone(),
            None => {
                warn!(
                    "APNs service not available — skipping VoIP push for user {}",
                    callee_id
                );
                return;
            }
        };

        if let Err(e) = apns_service
            .send_voip_push(
                token,
                caller_name,
                channel_id,
                call_type,
                caller_id,
                caller_name_opt,
                caller_full_name_opt,
                caller_profile_image_url_opt,
                call_request_opt,
                call_uuid_opt,
                call_ui_type,
                intent_type,
                request_description,
                urgency_level,
                is_one_time,
                location_type,
                frequency_type,
                call_request_images,
                accept_deep_link,
                end_deep_link,
                default_deep_link,
                livekit_token,
                store_name,
            )
            .await
        {
            warn!(
                "Failed to send VoIP push to iOS device for user {}: {}",
                callee_id, e
            );
        } else {
            info!(
                "Sent VoIP push to iOS device for user: {}, channel: {}",
                callee_id, channel_id
            );
        }
    }

    /// Send an Android FCM call notification.
    async fn send_android_fcm_notification(
        &self,
        token: &str,
        data: &CallNotificationData,
        caller_display_name: &str,
        call_uuid: Option<&str>,
        livekit_token: Option<&str>,
    ) {
        let firebase_service = FirebaseService::new(&self.config);

        let mut fcm_data = json!({
            "type": "INCOMING_CALL",
            "channel_id": data.channel_id,
            "caller_name": caller_display_name,
            "call_type": data.call_type,
            "caller_id": data.caller_id,
            "fullScreenIntent": "true",
            "importance": "high",
            "native_call_ui": "true",
            "call_ui_type": data.call_ui_type.as_deref().unwrap_or("store"),
        });

        if let Some(ref name) = data.caller_name {
            fcm_data["caller_name"] = json!(name);
        }
        if let Some(ref full_name) = data.caller_full_name {
            fcm_data["caller_full_name"] = json!(full_name);
        }
        if let Some(ref profile_url) = data.caller_profile_image_url {
            fcm_data["caller_profile_image_url"] = json!(profile_url);
        }
        if let Some(ref request) = data.call_request {
            fcm_data["call_request"] = json!(request);
        }
        if let Some(ref store_id) = data.store_id {
            fcm_data["store_id"] = json!(store_id);
        }
        if let Some(ref store_name) = data.store_name {
            fcm_data["store_name"] = json!(store_name);
        }
        if let Some(uuid) = call_uuid {
            fcm_data["call_uuid"] = json!(uuid);
        }
        if let Some(t) = livekit_token {
            fcm_data["token"] = json!(t);
        }
        // intent_type and request_description are available at the top level for all
        // call types; the questionnaire carries them for store calls and also adds the
        // remaining questionnaire-only fields.
        if let Some(ref val) = data.intent_type {
            fcm_data["intent_type"] = json!(val);
        }
        if let Some(ref val) = data.request_description {
            fcm_data["request_description"] = json!(val);
        }
        if let Some(ref q) = data.questionnaire {
            if data.intent_type.is_none() {
                fcm_data["intent_type"] = json!(q.intent_type);
            }
            if data.request_description.is_none() {
                fcm_data["request_description"] = json!(q.request_description);
            }
            fcm_data["urgency_level"] = json!(q.urgency_level);
            fcm_data["is_one_time"] = json!(q.is_one_time.to_string());
            fcm_data["location_type"] = json!(q.location_type);
            fcm_data["frequency_type"] = json!(q.frequency_type);
            if let Some(ref images) = q.call_request_images {
                fcm_data["call_request_images"] = json!(images);
            }
        }

        let token_param = livekit_token
            .map(|t| format!("?token={}", t))
            .unwrap_or_default();
        let accept_deep_link = format!("kudicall://call/accept/{}{}", data.channel_id, token_param);
        let end_deep_link = format!("kudicall://call/end/{}", data.channel_id);
        let default_deep_link = format!("kudicall://call/{}{}", data.channel_id, token_param);

        info!(
            "🤖 Sending FCM push to Android device for user: {}",
            data.callee_id
        );

        match firebase_service
            .send_call_notification(
                token,
                "Incoming Call",
                &format!("{} is calling", caller_display_name),
                fcm_data,
                Some(accept_deep_link),
                Some(end_deep_link),
                Some(default_deep_link),
            )
            .await
        {
            Ok(_) => {
                info!(
                    "✅ Sent FCM call notification to Android device for user: {}, channel: {}",
                    data.callee_id, data.channel_id
                );
            }
            Err(e) => {
                warn!(
                    "⚠️  FCM push failed for Android device (user {}): {}",
                    data.callee_id, e
                );
            }
        }
    }

    /// Send a "missed call" push notification to callees who never answered.
    ///
    /// This is a standard (non-VoIP) notification — it appears in the device's
    /// notification centre rather than triggering the CallKit full-screen UI.
    pub async fn send_missed_call_notification(
        &self,
        caller_id: &str,
        callee_ids: &[String],
        channel_id: &str,
    ) {
        if callee_ids.is_empty() {
            return;
        }

        let caller_name: String = match Uuid::parse_str(caller_id) {
            Ok(uid) => sqlx::query_scalar::<_, Option<String>>(
                "SELECT COALESCE(NULLIF(TRIM(first_name || ' ' || last_name), ''), phone_number) \
                 FROM users WHERE id = $1",
            )
            .bind(uid)
            .fetch_optional(&self.db_pool)
            .await
            .unwrap_or(None)
            .flatten()
            .unwrap_or_else(|| "Someone".to_string()),
            Err(_) => "Someone".to_string(),
        };

        let title = "Missed call";
        let body = format!("You missed a call from {}", caller_name);

        let firebase_service = FirebaseService::new(&self.config);

        for callee_id in callee_ids {
            let callee_uuid = match Uuid::parse_str(callee_id) {
                Ok(u) => u,
                Err(_) => {
                    warn!(
                        "send_missed_call_notification: invalid callee_id {}",
                        callee_id
                    );
                    continue;
                }
            };

            let device_row = sqlx::query(
                r#"
                SELECT fcm_token, platform
                FROM user_devices
                WHERE user_id = $1
                ORDER BY updated_at DESC
                LIMIT 1
                "#,
            )
            .bind(callee_uuid)
            .fetch_optional(&self.db_pool)
            .await;

            let (fcm_token, platform): (Option<String>, Option<String>) = match device_row {
                Ok(Some(row)) => (
                    row.try_get("fcm_token").ok().flatten(),
                    row.try_get("platform").ok(),
                ),
                _ => (None, None),
            };

            let data = json!({
                "type": "MISSED_CALL",
                "channel_id": channel_id,
                "caller_id": caller_id,
                "caller_name": caller_name,
            });

            match platform.as_deref() {
                Some("android") => {
                    if let Some(ref token) = fcm_token.filter(|t| !t.trim().is_empty()) {
                        match firebase_service
                            .send_notification(token, title, &body, Some(data))
                            .await
                        {
                            Ok(_) => info!(
                                "Sent missed call notification (Android FCM) to user {} channel {}",
                                callee_id, channel_id
                            ),
                            Err(e) => warn!(
                                "Failed to send missed call FCM to user {}: {}",
                                callee_id, e
                            ),
                        }
                    } else {
                        warn!(
                            "No FCM token for Android user {} — missed call notification skipped",
                            callee_id
                        );
                    }
                }
                Some("ios") => {
                    let ios_fcm_token: Option<String> = sqlx::query_scalar(
                        "SELECT device_token FROM users WHERE id = $1 AND device_token IS NOT NULL",
                    )
                    .bind(callee_uuid)
                    .fetch_optional(&self.db_pool)
                    .await
                    .unwrap_or(None);

                    if let Some(ref token) = ios_fcm_token.filter(|t| !t.trim().is_empty()) {
                        match firebase_service
                            .send_notification(token, title, &body, Some(data))
                            .await
                        {
                            Ok(_) => info!(
                                "Sent missed call notification (iOS FCM fallback) to user {} channel {}",
                                callee_id, channel_id
                            ),
                            Err(e) => warn!(
                                "Failed to send missed call FCM (iOS fallback) to user {}: {}",
                                callee_id, e
                            ),
                        }
                    } else {
                        info!(
                            "No FCM token for iOS user {} — missed call notification skipped \
                             (iOS app needs to also register a Firebase token via POST /user/device-token)",
                            callee_id
                        );
                    }
                }
                _ => {
                    let fallback: Option<String> = sqlx::query_scalar(
                        "SELECT device_token FROM users WHERE id = $1 AND device_token IS NOT NULL",
                    )
                    .bind(callee_uuid)
                    .fetch_optional(&self.db_pool)
                    .await
                    .unwrap_or(None);

                    if let Some(ref token) = fallback.filter(|t| !t.trim().is_empty()) {
                        match firebase_service
                            .send_notification(token, title, &body, Some(data))
                            .await
                        {
                            Ok(_) => info!(
                                "Sent missed call notification (fallback FCM) to user {} channel {}",
                                callee_id, channel_id
                            ),
                            Err(e) => warn!(
                                "Failed to send missed call FCM (fallback) to user {}: {}",
                                callee_id, e
                            ),
                        }
                    } else {
                        warn!(
                            "No device token for user {} — missed call notification skipped",
                            callee_id
                        );
                    }
                }
            }
        }
    }

    /// Check whether a user has muted calls.
    pub async fn is_user_calls_muted(&self, user_id: &str) -> bool {
        let user_uuid = match Uuid::parse_str(user_id) {
            Ok(uuid) => uuid,
            Err(_) => {
                warn!("Invalid user_id format: {}", user_id);
                return false;
            }
        };

        let is_muted: Option<bool> =
            sqlx::query_scalar("SELECT calls_muted FROM call_settings WHERE user_id = $1")
                .bind(user_uuid)
                .fetch_optional(&self.db_pool)
                .await
                .unwrap_or(None);

        is_muted.unwrap_or(false)
    }
}
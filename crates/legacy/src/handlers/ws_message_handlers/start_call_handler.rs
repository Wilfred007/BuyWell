// use crate::config::Config;
// use crate::db::DbPool;
// use crate::handlers::ws_handler::CallRequestMap;
// use crate::handlers::ws_handler::SendText;
// use crate::handlers::ws_handler::UserConnMap;
// use crate::handlers::ws_handler::WsOutgoingMessage;
// use crate::models::call::call_settings::CallAvailabilityMode;
// use crate::models::call::{CallNotificationData, CallSetupContext, QuestionnaireData};
// use crate::services::call::{
//     CallInitiationService, CallNotificationService, CallTimeoutService, CALL_TIMEOUT_SECONDS,
// };
// use crate::services::call_service::CallService;
// use crate::services::call_settings_service::CallSettingsService;
// use crate::services::pstn_fallback_service::{PstnFallbackJob, PstnFallbackService};
// use log::{error, info, warn};
// use redis::Client as RedisClient;
// use std::sync::Arc;
// use uuid::Uuid;

// /// Handle StartCall message
// pub async fn handle_start_call(
//     caller_id: String,
//     callee_id: Option<String>,
//     callee_ids: Option<Vec<String>>,
//     product_id: Option<i32>,
//     mut store_id: Option<String>,
//     keyword_id: Option<i32>,
//     call_type: String,
//     call_request: Option<String>,
//     intent_type: Option<String>,
//     request_description: Option<String>,
//     urgency_level: Option<String>,
//     is_one_time: Option<bool>,
//     location_type: Option<String>,
//     frequency_type: Option<String>,
//     call_request_images: Option<Vec<String>>,
//     questionnaire_confirmed: Option<bool>,
//     db_pool: DbPool,
//     redis: Arc<RedisClient>,
//     config: Arc<Config>,
//     call_service: Arc<CallService>,
//     user_map: UserConnMap,
//     call_request_map: CallRequestMap,
//     pstn_fallback_service: Arc<PstnFallbackService>,
//     call_settings_service: CallSettingsService,
// ) {
//     info!("🎯 CALL FLOW: handle_start_call invoked - caller: {}, callee: {:?}, callees: {:?}", 
//         caller_id, callee_id, callee_ids);
    
//     // Resolve keyword_id to store_id if provided
//     if let Some(kw_id) = keyword_id {
//         if store_id.is_none() {
//             match sqlx::query_scalar::<_, String>(
//                 "SELECT store_id::text FROM store_keywords WHERE keyword_id = $1"
//             )
//             .bind(kw_id)
//             .fetch_optional(&db_pool)
//             .await {
//                 Ok(Some(resolved_store)) => {
//                     store_id = Some(resolved_store);
//                     info!("Resolved keyword_id {} to store_id {:?}", kw_id, store_id);
//                 }
//                 Ok(None) => {
//                     warn!("Keyword {} not found", kw_id);
//                     send_error(&user_map, &caller_id, &format!("Keyword {} not found", kw_id));
//                     return;
//                 }
//                 Err(e) => {
//                     error!("Failed to resolve keyword_id {}: {}", kw_id, e);
//                     send_error(&user_map, &caller_id, "Failed to resolve keyword");
//                     return;
//                 }
//             }
//         }
//     }
    
//     // Build initial callees list
//     let initial_callees = if let Some(ids) = callee_ids {
//         ids
//     } else if let Some(id) = callee_id {
//         vec![id]
//     } else {
//         Vec::new()
//     };

//     // Build questionnaire if this is a store/keyword call
//     let is_store_or_keyword_call = product_id.is_some() || store_id.is_some();
//     let questionnaire = if is_store_or_keyword_call {
//         // Validate all fields are present
//         if intent_type.is_none()
//             || request_description.is_none()
//             || urgency_level.is_none()
//             || is_one_time.is_none()
//             || location_type.is_none()
//             || frequency_type.is_none()
//             || questionnaire_confirmed != Some(true)
//         {
//             send_error(&user_map, &caller_id, "Call questionnaire is required for store/keyword calls. All fields must be completed and confirmed.");
//             return;
//         }

//         Some(QuestionnaireData {
//             intent_type: intent_type.unwrap(),
//             request_description: request_description.unwrap(),
//             urgency_level: urgency_level.unwrap(),
//             is_one_time: is_one_time.unwrap(),
//             location_type: location_type.unwrap(),
//             frequency_type: frequency_type.unwrap(),
//             call_request_images: call_request_images.clone(),
//             confirmed: questionnaire_confirmed.unwrap(),
//         })
//     } else {
//         None
//     };

//     // Generate channel_id
//     let channel_id = Uuid::new_v4().to_string();

//     // Create call setup context
//     let context = CallSetupContext {
//         caller_id: caller_id.clone(),
//         initial_callees,
//         product_id,
//         store_id: store_id.clone(),
//         call_type: call_type.clone(),
//         call_request: call_request.clone(),
//         channel_id: channel_id.clone(),
//         questionnaire: questionnaire.clone(),
//     };

//     // Store call_request in shared map for later retrieval
//     call_request_map.insert(channel_id.clone(), call_request.clone());

//     // Initialize initiation service
//     let initiation_service = CallInitiationService::new(
//         db_pool.clone(),
//         redis.clone(),
//         config.clone(),
//         call_service.clone(),
//     );

//     // Validate call parameters
//     if let Err(e) = initiation_service.validate_call_params(&context) {
//         send_error(&user_map, &caller_id, &e.message);
//         return;
//     }

//     // Resolve recipients (product/store IDs to user IDs)
//     let recipients = match initiation_service.resolve_recipients(&context).await {
//         Ok(r) => r,
//         Err(e) => {
//             error!("Failed to resolve recipients: {}", e);
//             send_error(
//                 &user_map,
//                 &caller_id,
//                 &format!("Failed to resolve recipients: {}", e),
//             );
//             return;
//         }
//     };

//     // Check if call should be queued (all recipients busy)
//     match initiation_service
//         .check_and_enqueue_if_needed(&recipients, &context)
//         .await
//     {
//         Ok(Some(queue_id)) => {
//             info!("Call queued with queue_id: {}", queue_id);
//             // Get queue position and notify caller
//             let queue_service = crate::services::call_queue_service::CallQueueService::new(
//                 db_pool.clone(),
//                 (*config).clone(),
//             );
//             if let Ok(Some(position_info)) = queue_service
//                 .get_queue_position(Uuid::parse_str(&queue_id).unwrap())
//                 .await
//             {
//                 if let Some(sessions) = user_map.get(&caller_id) {
//                     let queue_msg = WsOutgoingMessage::QueuePosition {
//                         position: position_info.position,
//                         total_in_queue: position_info.total_in_queue,
//                     };
//                     if let Ok(json) = serde_json::to_string(&queue_msg) {
//                         for session in sessions.iter() {
//                             session.do_send(SendText(json.clone()));
//                         }
//                     }
//                 }
//             }
//             return;
//         }
//         Ok(None) => {
//             // Continue with normal call flow
//             info!("No queueing needed, proceeding with call");
//         }
//         Err(e) => {
//             error!("Queue check failed: {}", e);
//             send_error(&user_map, &caller_id, &e.to_string());
//             return;
//         }
//     }

//     info!(
//         "StartCall: caller_id={}, callees={:?}, call_type={}, channel_id={}",
//         caller_id, recipients.callee_ids, call_type, channel_id
//     );

//     // Create call records in database
//     if let Err(e) = initiation_service
//         .create_call_records(&context, &recipients)
//         .await
//     {
//         error!("Failed to create call records: {}", e);
//         send_error(&user_map, &caller_id, "Failed to create call records");
//         return;
//     }

//     // Fetch participant profiles
//     let participant_ctx = match initiation_service
//         .fetch_participant_profiles(&context, &recipients)
//         .await
//     {
//         Ok(ctx) => ctx,
//         Err(e) => {
//             error!("Failed to fetch participant profiles: {}", e);
//             send_error(
//                 &user_map,
//                 &caller_id,
//                 "Failed to fetch participant profiles",
//             );
//             return;
//         }
//     };

//     // Notify caller that call started (ringing) with callee profiles
//     if let Some(sessions) = user_map.get(&caller_id) {
//         // Generate LiveKit token for caller so they can join the room immediately
//         let caller_token = crate::utils::livekit::LiveKitTokenService::create_token(
//             &config.direct_call.livekit_api_key,
//             &config.direct_call.livekit_api_secret,
//             &caller_id,
//             &channel_id,
//             Some(3600),
//         )
//         .ok();

//         let call_started = WsOutgoingMessage::CallStarted {
//             channel_id: channel_id.clone(),
//             status: "ringing".to_string(),
//             callee_profiles: participant_ctx.callee_profiles.clone(),
//             call_request: call_request.clone(),
//             token: caller_token,
//         };
//         if let Ok(json) = serde_json::to_string(&call_started) {
//             info!(
//                 "Sending call_started (ringing) to caller {} ({} session(s)) with {} callee profile(s) and LiveKit token",
//                 caller_id,
//                 sessions.len(),
//                 participant_ctx.callee_profiles.len()
//             );
//             for session in sessions.iter() {
//                 session.do_send(SendText(json.clone()));
//             }
//         }
//     }

//     // Get caller info for notifications
//     let (caller_name, caller_full_name, caller_profile_image_url) =
//         match participant_ctx.caller_profile {
//             Some(ref profile) => (
//                 profile.name.clone(),
//                 profile.full_name.clone(),
//                 profile.profile_image_url.clone(),
//             ),
//             None => (None, None, None),
//         };

//     // Notify all callees of incoming call (ringing)
//     let notification_service =
//         CallNotificationService::new(db_pool.clone(), redis.clone(), config.clone());

//     for callee_id in &recipients.callee_ids {
//         // Normalize callee_id to ensure it matches user_map key format (lowercase, trimmed)
//         let normalized_callee_id = callee_id.to_lowercase().trim().to_string();

//         // Check if callee has muted calls
//         if notification_service
//             .is_user_calls_muted(&normalized_callee_id)
//             .await
//         {
//             info!(
//                 "Callee {} has muted calls, skipping notification",
//                 normalized_callee_id
//             );
//             continue;
//         }

//         // Check callee availability_mode (Phase 4)
//         let availability_mode = match Uuid::parse_str(&normalized_callee_id) {
//             Ok(callee_uuid) => call_settings_service
//                 .get_call_settings(callee_uuid)
//                 .await
//                 .ok()
//                 .flatten()
//                 .map(|s| s.availability_mode),
//             Err(_) => {
//                 // If UUID parse fails, assume normal mode (not OfflineOnly)
//                 None
//             }
//         };

//         // If OfflineOnly mode: skip WebSocket/Firebase, enqueue PSTN immediately
//         if availability_mode == Some(CallAvailabilityMode::OfflineOnly) {
//             info!(
//                 "Callee {} has OfflineOnly mode - skipping WebSocket/Firebase, enqueueing PSTN immediately",
//                 normalized_callee_id
//             );
//             let job = PstnFallbackJob {
//                 channel_id: channel_id.clone(),
//                 callee_id: normalized_callee_id.clone(),
//                 caller_id: caller_id.clone(),
//                 call_uuid: None,
//                 store_id: recipients
//                     .get_store_id(&normalized_callee_id)
//                     .or_else(|| recipients.get_store_id(callee_id))
//                     .cloned(),
//                 preferred_sim: None,
//             };
//             if let Err(e) = pstn_fallback_service.enqueue(job) {
//                 warn!(
//                     "PSTN fallback enqueue failed for OfflineOnly callee {}: {}",
//                     normalized_callee_id, e
//                 );
//             } else {
//                 info!(
//                     "PSTN fallback job enqueued immediately for OfflineOnly callee {}",
//                     normalized_callee_id
//                 );
//             }
//             // Skip WebSocket/Firebase notifications for OfflineOnly
//             continue;
//         }

//         // Send WebSocket message if connected
//         // Try both normalized and original format for backward compatibility
//         let sessions = user_map
//             .get(&normalized_callee_id)
//             .or_else(|| user_map.get(callee_id));

//         if let Some(sessions) = sessions {
//             info!(
//                 "Notifying callee {} (normalized: {}) of incoming call from {} via WebSocket ({} session(s), ringing)",
//                 callee_id, normalized_callee_id, caller_id, sessions.len()
//             );

//             // Use normalized_callee_id for store_id lookup, but fallback to original if needed
//             let store_id_for_incoming = recipients
//                 .get_store_id(&normalized_callee_id)
//                 .or_else(|| recipients.get_store_id(callee_id))
//                 .map(|s| s.clone());

//             // Build questionnaire fields for message
//             let (intent, desc, urgency, one_time, location, frequency, call_request_images) =
//                 if let Some(ref q) = questionnaire {
//                     (
//                         Some(q.intent_type.clone()),
//                         Some(q.request_description.clone()),
//                         Some(q.urgency_level.clone()),
//                         Some(q.is_one_time),
//                         Some(q.location_type.clone()),
//                         Some(q.frequency_type.clone()),
//                         q.call_request_images.clone(),
//                     )
//                 } else {
//                     (None, None, None, None, None, None, None)
//                 };

//             // Generate LiveKit token for the callee so they can join the room immediately
//             // on tap — avoids a round-trip to fetch the token after accepting.
//             let ws_livekit_token = crate::utils::livekit::LiveKitTokenService::create_token(
//                 &config.direct_call.livekit_api_key,
//                 &config.direct_call.livekit_api_secret,
//                 &normalized_callee_id,
//                 &channel_id,
//                 Some(3600),
//             )
//             .ok();

//             let incoming_call = WsOutgoingMessage::IncomingCall {
//                 caller_id: caller_id.clone(),
//                 caller_name: caller_name.clone(),
//                 caller_full_name: caller_full_name.clone(),
//                 caller_profile_image_url: caller_profile_image_url.clone(),
//                 call_type: call_type.clone(),
//                 channel_id: channel_id.clone(),
//                 status: "ringing".to_string(),
//                 token: ws_livekit_token, // ← was always None, now populated
//                 call_request: call_request.clone(),
//                 store_id: store_id_for_incoming,
//                 intent_type: intent,
//                 request_description: desc,
//                 urgency_level: urgency,
//                 is_one_time: one_time,
//                 location_type: location,
//                 frequency_type: frequency,
//                 call_request_images: call_request_images,
//             };

//             if let Ok(json) = serde_json::to_string(&incoming_call) {
//                 for session in sessions.iter() {
//                     session.do_send(SendText(json.clone()));
//                 }
//             }
//             // Always send push notification even when online via WebSocket.
//             // The app may go to background/lock screen between WebSocket delivery
//             // and the user responding — the push ensures the native call UI appears.
//             info!(
//                 "Callee {} is online via WebSocket; also sending push notification as fallback for lock screen.",
//                 normalized_callee_id
//             );
//         } else {
//             // Callee is offline (not connected via WebSocket)
//             info!(
//                 "Callee {} (normalized: {}) not connected via WebSocket. Checking offline_calls_enabled.",
//                 callee_id, normalized_callee_id
//             );

//             // Check if offline calls are enabled for this callee
//             let offline_calls_enabled = match Uuid::parse_str(&normalized_callee_id) {
//                 Ok(callee_uuid) => call_settings_service
//                     .get_call_settings(callee_uuid)
//                     .await
//                     .ok()
//                     .flatten()
//                     .map(|s| s.offline_calls_enabled)
//                     .unwrap_or(false),
//                 Err(_) => {
//                     warn!(
//                         "Failed to parse callee_id as UUID: {}",
//                         normalized_callee_id
//                     );
//                     false
//                 }
//             };

//             if offline_calls_enabled {
//                 // Offline calls enabled - notify caller about offline call option
//                 info!(
//                     "Callee {} has offline_calls_enabled=true. Showing offline call option to caller.",
//                     normalized_callee_id
//                 );

//                 if let Some(sessions) = user_map.get(&caller_id) {
//                     let offline_call_msg = WsOutgoingMessage::OfflineCallAvailable {
//                         channel_id: channel_id.clone(),
//                         callee_id: normalized_callee_id.clone(),
//                         message:
//                             "This person is not available. You can call them using an offline call."
//                                 .to_string(),
//                     };
//                     if let Ok(json) = serde_json::to_string(&offline_call_msg) {
//                         info!(
//                             "Sending OfflineCallAvailable to caller {} for offline callee {}",
//                             caller_id, normalized_callee_id
//                         );
//                         for session in sessions.iter() {
//                             session.do_send(SendText(json.clone()));
//                         }
//                     }
//                 }
//                 // Still fall through to send the push notification below —
//                 // the VoIP/FCM push will wake the device even when offline_calls_enabled.
//             } else {
//                 // offline_calls_enabled=false — still send VoIP/FCM push.
//                 // The push is what wakes a locked or backgrounded device; it is not
//                 // an "offline call" feature. Suppressing it here meant calls only
//                 // worked when the app was already open in the foreground.
//                 info!(
//                     "Callee {} is offline (offline_calls_enabled=false) — still sending VoIP/FCM push to wake device.",
//                     normalized_callee_id
//                 );
//             }
//         }

//         // Send push notification (APNs VoIP for iOS, FCM for Android).
//         // This runs for ALL callees regardless of WebSocket status:
//         //   - Online callee: push triggers native call UI if phone locks during ringing
//         //   - Offline callee with offline_calls_enabled: push wakes the device
//         info!(
//             "🚀 CALL FLOW: Preparing push notification for callee {} (normalized: {}) (channel: {}, caller: {})",
//             callee_id, normalized_callee_id, channel_id, caller_id
//         );

//         let store_id_for_notification = recipients
//             .get_store_id(&normalized_callee_id)
//             .or_else(|| recipients.get_store_id(callee_id))
//             .map(|s| s.clone());

//         let notification_data = CallNotificationData {
//             callee_id: normalized_callee_id.clone(),
//             caller_id: caller_id.clone(),
//             caller_name: caller_name.clone(),
//             caller_full_name: caller_full_name.clone(),
//             caller_profile_image_url: caller_profile_image_url.clone(),
//             call_type: call_type.clone(),
//             channel_id: channel_id.clone(),
//             call_request: call_request.clone(),
//             store_id: store_id_for_notification.clone(),
//             questionnaire: questionnaire.clone(),
//             call_ui_type: Some(if store_id_for_notification.is_some() {
//                 "store".to_string()
//             } else {
//                 "direct".to_string()
//             }),
//             call_uuid: None, // Will be fetched in notification service
//             token: None,
//         };

//         let notif_service = notification_service.clone();
//         info!("🔥 CALL FLOW: Spawning async task to send notification for callee: {}", normalized_callee_id.clone());
//         actix_rt::spawn(async move {
//             info!("📲 CALL FLOW: Inside spawned task, about to call send_firebase_call_notification for callee: {}", notification_data.callee_id);
//             notif_service
//                 .send_firebase_call_notification(&notification_data)
//                 .await;
//             info!("✅ CALL FLOW: Finished send_firebase_call_notification for callee: {}", notification_data.callee_id);
//         });
//     }

//     // Schedule call timeout (Phase 4: with PSTN fallback phase 1 check)
//     let timeout_service = CallTimeoutService::new(db_pool.clone(), call_service.clone())
//         .with_pstn_fallback(pstn_fallback_service.clone());
//     timeout_service.schedule_timeout(
//         channel_id.clone(),
//         caller_id.clone(),
//         recipients.callee_ids.clone(),
//         CALL_TIMEOUT_SECONDS,
//     );

//     // Spawn timeout notification task
//     // NOTE: This task is redundant - the CallTimeoutService already handles timeouts properly
//     // by checking if the call is still ringing before ending it. This task was causing premature
//     // call termination when calls were successfully accepted. We keep it for backward compatibility
//     // but it now checks the call status before sending CallEnded.
//     // Also checks for offline_calls_enabled after timeout to offer offline call option.
//     let user_map_timeout = user_map.clone();
//     let call_request_map_timeout = call_request_map.clone();
//     let channel_id_timeout = channel_id.clone();
//     let caller_id_timeout = caller_id.clone();
//     let db_pool_timeout = db_pool.clone();
//     let call_settings_service_timeout = call_settings_service.clone();
//     let recipients_timeout = recipients.clone();
//     let call_service_timeout = call_service.clone();
//     let pstn_fallback_service_timeout = pstn_fallback_service.clone();
//     let notification_service_timeout = notification_service.clone();

//     actix_rt::spawn(async move {
//         tokio::time::sleep(tokio::time::Duration::from_secs(CALL_TIMEOUT_SECONDS)).await;

//         // Check if call is still ringing before sending timeout notification
//         // If the call was accepted or already ended, don't send CallEnded
//         let current_calls_result: Result<Vec<_>, _> = sqlx::query_as!(
//             crate::models::call::call::Call,
//             r#"
//             SELECT id, caller_id, callee_id, call_type, channel_id, token, status, store_id,
//                    intent_type as "intent_type: _", request_description, urgency_level as "urgency_level: _",
//                    is_one_time, location_type as "location_type: _", frequency_type as "frequency_type: _",
//                    questionnaire_confirmed, created_at
//             FROM calls
//             WHERE channel_id = $1
//             "#,
//             channel_id_timeout
//         )
//         .fetch_all(&db_pool_timeout)
//         .await;

//         let current_calls = match current_calls_result {
//             Ok(c) => c,
//             Err(e) => {
//                 warn!(
//                     "Timeout task: Failed to check call status for channel {}: {} - skipping timeout notification",
//                     channel_id_timeout, e
//                 );
//                 return;
//             }
//         };

//         if current_calls.is_empty() {
//             info!(
//                 "Timeout task: Call for channel {} no longer exists - skipping timeout notification",
//                 channel_id_timeout
//             );
//             // Clean up call_request from map
//             call_request_map_timeout.remove(&channel_id_timeout);
//             return;
//         }

//         // Only skip sending CallEnded if the call was successfully accepted (ongoing call).
//         // If status is "ended" (possibly written by CallTimeoutService) we still need to
//         // notify WebSocket participants — they will not have received the event otherwise.
//         // If status is "declined" the ringing UI should also be dismissed, so we send too.
//         let already_accepted = current_calls.iter().any(|c| c.status == "accepted");

//         if already_accepted {
//             info!(
//                 "Timeout task: Call for channel {} was accepted - skipping timeout notification",
//                 channel_id_timeout
//             );
//             // Clean up call_request from map
//             call_request_map_timeout.remove(&channel_id_timeout);
//             return;
//         }

//         // Note: Offline call option is now shown immediately when call starts (if callee is offline)
//         // After 30 seconds timeout, always end the call regardless of offline call option status

//         // Call is still ringing after timeout - get timeout context and notify participants
//         // Create a new CallTimeoutService instance for this task
//         let timeout_service_for_task =
//             CallTimeoutService::new(db_pool_timeout.clone(), call_service_timeout.clone())
//                 .with_pstn_fallback(pstn_fallback_service_timeout.clone());

//         let timeout_ctx = match timeout_service_for_task
//             .get_timeout_context(&channel_id_timeout)
//             .await
//         {
//             Ok(ctx) => ctx,
//             Err(e) => {
//                 warn!(
//                     "Timeout task: Failed to get timeout context for channel {}: {} - skipping timeout notification",
//                     channel_id_timeout, e
//                 );
//                 // Clean up call_request from map
//                 call_request_map_timeout.remove(&channel_id_timeout);
//                 return;
//             }
//         };

//         // Send CallEnded message to all participants
//         for participant_id in &timeout_ctx.participants {
//             if let Some(sessions) = user_map_timeout.get(participant_id) {
//                 let call_ended = WsOutgoingMessage::CallEnded {
//                     channel_id: channel_id_timeout.clone(),
//                     ended_by: "system".to_string(),
//                 };

//                 if let Ok(json) = serde_json::to_string(&call_ended) {
//                     info!(
//                         "Timeout task: Sending call_ended (timeout) to participant {}",
//                         participant_id
//                     );
//                     for session in sessions.iter() {
//                         session.do_send(SendText(json.clone()));
//                     }
//                 }
//             }
//         }

//         // Send missed call push to each callee who didn't answer
//         let callee_ids_for_missed: Vec<String> = timeout_ctx
//             .participants
//             .iter()
//             .filter(|id| id.as_str() != caller_id_timeout.as_str())
//             .cloned()
//             .collect();

//         notification_service_timeout
//             .send_missed_call_notification(
//                 &caller_id_timeout,
//                 &callee_ids_for_missed,
//                 &channel_id_timeout,
//             )
//             .await;

//         // Clean up call_request from map
//         call_request_map_timeout.remove(&channel_id_timeout);
//     });
// }

// /// Helper to send error message to user
// fn send_error(user_map: &UserConnMap, user_id: &str, message: &str) {
//     if let Some(sessions) = user_map.get(user_id) {
//         let err = WsOutgoingMessage::Error {
//             message: message.to_string(),
//         };
//         if let Ok(json) = serde_json::to_string(&err) {
//             for session in sessions.iter() {
//                 session.do_send(SendText(json.clone()));
//             }
//         }
//     }
// }


use crate::config::Config;
use crate::db::DbPool;
use crate::handlers::ws_handler::CallRequestMap;
use crate::handlers::ws_handler::SendText;
use crate::handlers::ws_handler::UserConnMap;
use crate::handlers::ws_handler::WsOutgoingMessage;
use crate::models::call::call_settings::CallAvailabilityMode;
use crate::models::call::{CallNotificationData, CallSetupContext, QuestionnaireData};
use crate::services::call::{
    BulkCallContext, BulkDispatchSignalMap, BulkSignal,
    CallInitiationService, CallNotificationService, CallTimeoutService, CALL_TIMEOUT_SECONDS,
    build_category_candidates, build_keyword_candidates, run_bulk_dispatch,
};
use crate::services::call_service::CallService;
use crate::services::call_settings_service::CallSettingsService;
use crate::services::call::profile::CallProfileService;
use crate::services::direct_call_service::DirectCallService;
use crate::services::pstn_fallback_service::{PstnFallbackJob, PstnFallbackService};
use log::{error, info, warn};
use redis::Client as RedisClient;
use std::sync::Arc;
use tokio::sync::mpsc;
use uuid::Uuid;

pub async fn handle_start_call(
    caller_id: String,
    batch_id: Option<String>,   // NEW: Batch identifier from /v1/calls/batch-candidates
    id_type: Option<String>,    // New unified routing field
    callee_id: Option<String>,  // Unified callee id (new) or legacy direct user id
    callee_ids: Option<Vec<String>>,
    product_id: Option<i32>,    // Legacy alias for category_id
    mut store_id: Option<String>,
    keyword_id: Option<i32>,    // Legacy integer keyword id
    call_type: String,
    call_request: Option<String>,
    intent_type: Option<String>,
    request_description: Option<String>,
    urgency_level: Option<String>,
    is_one_time: Option<bool>,
    location_type: Option<String>,
    frequency_type: Option<String>,
    call_request_images: Option<Vec<String>>,
    questionnaire_confirmed: Option<bool>,
    caller_latitude: Option<f64>,
    caller_longitude: Option<f64>,
    requires_escrow: Option<bool>,
    db_pool: DbPool,
    redis: Arc<RedisClient>,
    config: Arc<Config>,
    call_service: Arc<CallService>,
    user_map: UserConnMap,
    call_request_map: CallRequestMap,
    bulk_dispatch_signals: BulkDispatchSignalMap,
    pstn_fallback_service: Arc<PstnFallbackService>,
    direct_call_service: Arc<DirectCallService>,
    call_settings_service: CallSettingsService,
) {
    info!(
        "🎯 CALL FLOW: handle_start_call — caller: {}, batch_id: {:?}, id_type: {:?}, callee_id: {:?}",
        caller_id, batch_id, id_type, callee_id
    );

    // -----------------------------------------------------------------------
    // BATCH DISPATCH PATH: If batch_id is provided, use immutable snapshot
    // -----------------------------------------------------------------------
    if let Some(batch_uuid_str) = batch_id {
        info!("🔄 Batch dispatch path: batch_id={}", batch_uuid_str);

        let batch_uuid = match Uuid::parse_str(&batch_uuid_str) {
            Ok(uuid) => uuid,
            Err(_) => {
                send_error(&user_map, &caller_id, "Invalid batch_id format");
                return;
            }
        };

        // Get routing session by batch_id
        let routing_service = crate::services::call::routing_session_service::RoutingSessionService::new(
            db_pool.clone(),
            (*config).clone(),
        );

        let session = match routing_service.get_session_by_batch_id(batch_uuid).await {
            Ok(Some(s)) => s,
            Ok(None) => {
                send_error(&user_map, &caller_id, "Batch not found. Please refresh candidates.");
                return;
            }
            Err(e) => {
                error!("Failed to get batch: {}", e);
                send_error(&user_map, &caller_id, "Failed to retrieve batch");
                return;
            }
        };

        // Validate ownership
        if session.customer_id.to_string() != caller_id {
            error!("Batch ownership mismatch: session.customer_id={}, caller_id={}", session.customer_id, caller_id);
            send_error(&user_map, &caller_id, "Unauthorized: Batch does not belong to you");
            return;
        }

        // Check expiry
        if let Some(expires) = session.expires_at {
            if expires < chrono::Utc::now() {
                warn!("Batch expired: expires_at={}, now={}", expires, chrono::Utc::now());
                send_error(&user_map, &caller_id, "Batch snapshot expired. Please refresh candidates and try again.");
                return;
            }
        }

        // Validate questionnaire for batch calls (ONLY required fields)
        // Other fields (urgency_level, is_one_time, location_type, frequency_type) 
        // can be sent later via questionnaire_update
        if intent_type.is_none()
            || request_description.is_none()
            || questionnaire_confirmed != Some(true)
        {
            send_error(&user_map, &caller_id, "intent_type and request_description are required for batch calls. These fields must be filled and confirmed.");
            return;
        }

        // Check if already started
        if session.status != "PREVIEWED" {
            if session.status == "RINGING" || session.status == "REVIEWING" || session.status == "CONNECTED" {
                info!("Batch already started, status={}, returning existing state", session.status);
                // Idempotent: notify about existing channel
                if let Some(ch_id) = &session.channel_id {
                    if let Some(sessions) = user_map.get(&caller_id) {
                        let already_started = crate::handlers::ws_handler::WsOutgoingMessage::CallDispatchingStarted {
                            event_id: Uuid::new_v4(),
                            batch_id: Some(batch_uuid),
                            channel_id: ch_id.clone(),
                            queue_size: 0, // Client should use recovery endpoint for full state
                            revision: session.revision,
                        };
                        if let Ok(json) = serde_json::to_string(&already_started) {
                            for ws_session in sessions.iter() {
                                ws_session.do_send(crate::handlers::ws_handler::SendText(json.clone()));
                            }
                        }
                    }
                }
                return;
            } else {
                send_error(&user_map, &caller_id, &format!("Batch already finished with status: {}", session.status));
                return;
            }
        }

        // Build questionnaire from request (use defaults for optional fields)
        let questionnaire = crate::models::call::QuestionnaireData {
            intent_type: intent_type.unwrap(),
            request_description: request_description.unwrap(),
            urgency_level: urgency_level.unwrap_or("not_urgent".to_string()),
            is_one_time: is_one_time.unwrap_or(false),
            location_type,
            frequency_type: frequency_type.unwrap_or("once".to_string()),
            call_request_images: call_request_images.clone(),
            confirmed: true,
        };

        // Generate channel_id
        let channel_id = Uuid::new_v4().to_string();
        info!("Generated channel_id for batch: {}", channel_id);

        // Activate batch (update with channel_id and questionnaire)
        let activated_session = match routing_service.activate_batch(
            session.id,
            channel_id.clone(),
            &questionnaire,
        ).await {
            Ok(s) => s,
            Err(e) => {
                error!("Failed to activate batch: {}", e);
                send_error(&user_map, &caller_id, "Failed to start batch dispatch");
                return;
            }
        };

        info!("Batch activated: session_id={}, channel_id={}, revision={}", 
            activated_session.id, channel_id, activated_session.revision);

        // Get queue size
        let queue_size: i64 = sqlx::query_scalar(
            "SELECT COUNT(*) FROM vendor_queue WHERE routing_session_id = $1"
        )
        .bind(session.id)
        .fetch_one(&db_pool)
        .await
        .unwrap_or(0);

        // Emit CallDispatchingStarted event
        if let Some(sessions) = user_map.get(&caller_id) {
            let start_event = crate::handlers::ws_handler::WsOutgoingMessage::CallDispatchingStarted {
                event_id: Uuid::new_v4(),
                batch_id: Some(batch_uuid),
                channel_id: channel_id.clone(),
                queue_size: queue_size as i32,
                revision: activated_session.revision,
            };

            if let Ok(json) = serde_json::to_string(&start_event) {
                for ws_session in sessions.iter() {
                    ws_session.do_send(crate::handlers::ws_handler::SendText(json.clone()));
                }
            }
            info!("Emitted CallDispatchingStarted: batch_id={}, queue_size={}", batch_uuid, queue_size);
        }

        // Start sequential routing
        let sequential_service = crate::services::call::sequential_routing_service::SequentialRoutingService::new(
            db_pool.clone(),
            redis.clone(),
            config.clone(),
            call_service.clone(),
        );

        match sequential_service.ring_next_vendor(session.id, &channel_id, user_map.clone()).await {
            Ok(true) => info!("✅ Batch dispatch started successfully, first vendor ringing"),
            Ok(false) => {
                warn!("⚠️ No vendors available to ring");
                send_error(&user_map, &caller_id, "No vendors currently available");
            }
            Err(e) => {
                error!("❌ Failed to ring next vendor: {}", e);
                send_error(&user_map, &caller_id, "Failed to start vendor ringing");
            }
        }

        return; // EXIT - batch dispatch path complete
    }

    // -----------------------------------------------------------------------
    // CONTINUE WITH EXISTING NON-BATCH CALL LOGIC
    // -----------------------------------------------------------------------
    info!(
        "🎯 CALL FLOW: handle_start_call (non-batch) — caller: {}, id_type: {:?}, callee_id: {:?}",
        caller_id, id_type, callee_id
    );

    // -----------------------------------------------------------------------
    // Normalise id_type: if the new field is present, route by it.
    // If not, infer from which legacy fields are set (backward compat).
    // -----------------------------------------------------------------------
    let effective_id_type: String = if let Some(ref t) = id_type {
        // Accept "product_id" as a backward-compat alias for "category_id" (spec §11).
        if t == "product_id" { "category_id".to_string() } else { t.clone() }
    } else if callee_ids.is_some() || (callee_id.is_some() && store_id.is_none() && product_id.is_none() && keyword_id.is_none()) {
        "callee_id".to_string()
    } else if store_id.is_some() {
        "store_id".to_string()
    } else if product_id.is_some() {
        "category_id".to_string()
    } else if keyword_id.is_some() {
        "keyword_id".to_string()
    } else {
        send_error(&user_map, &caller_id, "id_type is required");
        return;
    };

    // Validate id_type is one of the five allowed values.
    match effective_id_type.as_str() {
        "callee_id" | "store_id" | "category_id" | "keyword_id" | "phone_number" => {}
        other => {
            send_error(&user_map, &caller_id, &format!("Unknown id_type '{}'. Must be one of: callee_id, store_id, category_id, keyword_id, phone_number", other));
            return;
        }
    }

    // -----------------------------------------------------------------------
    // Offline-contact-calling path: dial a non-app phone number over PSTN.
    // Not folded into the bulk-dispatch path below — the target is fixed,
    // there is no candidate ranking. See offline_contact_call_handler.rs.
    // -----------------------------------------------------------------------
    if effective_id_type == "phone_number" {
        crate::handlers::ws_message_handlers::offline_contact_call_handler::handle_offline_contact_call(
            caller_id,
            callee_id,
            db_pool,
            user_map,
            pstn_fallback_service,
            direct_call_service,
        )
        .await;
        return;
    }

    // -----------------------------------------------------------------------
    // Bulk dispatch path: category_id and keyword_id
    // -----------------------------------------------------------------------
    if effective_id_type == "category_id" || effective_id_type == "keyword_id" {
        let notification_service = Arc::new(CallNotificationService::new(
            db_pool.clone(),
            redis.clone(),
            config.clone(),
        ));
        handle_bulk_dispatch(
            caller_id,
            effective_id_type,
            callee_id,
            product_id,
            keyword_id,
            call_type,
            intent_type,
            request_description,
            urgency_level,
            is_one_time,
            location_type,
            frequency_type,
            call_request_images,
            questionnaire_confirmed,
            caller_latitude,
            caller_longitude,
            requires_escrow.unwrap_or(false),
            db_pool,
            config,
            user_map,
            bulk_dispatch_signals,
            notification_service,
        )
        .await;
        return;
    }

    // When id_type is "store_id", move the value from callee_id to store_id
    if effective_id_type == "store_id" {
        // If store_id is not already set, use callee_id as the store_id
        if store_id.is_none() {
            if let Some(ref cid) = callee_id {
                store_id = Some(cid.clone());
                info!("Using callee_id as store_id for store call: {}", cid);
            } else {
                send_error(&user_map, &caller_id, "callee_id is required when id_type is store_id");
                return;
            }
        }
        
        // Legacy: resolve old integer keyword_id to store_id
        if let Some(kw_id) = keyword_id {
            match sqlx::query_scalar::<_, String>(
                "SELECT store_id::text FROM store_keywords WHERE keyword_id = $1",
            )
            .bind(kw_id)
            .fetch_optional(&db_pool)
            .await
            {
                Ok(Some(resolved_store)) => {
                    store_id = Some(resolved_store);
                    info!("Legacy: resolved keyword_id {} to store_id {:?}", kw_id, store_id);
                }
                Ok(None) => {
                    send_error(&user_map, &caller_id, &format!("Keyword {} not found", kw_id));
                    return;
                }
                Err(e) => {
                    error!("Failed to resolve keyword_id {}: {}", kw_id, e);
                    send_error(&user_map, &caller_id, "Failed to resolve keyword");
                    return;
                }
            }
        }
    }

    // Build initial callees list
    // For store calls, initial_callees should be empty (will be resolved later)
    // For direct calls, use callee_id or callee_ids
    let initial_callees = if effective_id_type == "store_id" {
        Vec::new()  // Store calls: callees will be resolved from store owner + team members
    } else if let Some(ids) = callee_ids {
        ids
    } else if let Some(ref id) = callee_id {
        vec![id.clone()]
    } else {
        Vec::new()
    };

    // Self-call guard for direct user calls (spec §3, rule 4).
    if effective_id_type == "callee_id" {
        if let Some(ref cid) = callee_id {
            if cid.eq_ignore_ascii_case(&caller_id) {
                send_error(&user_map, &caller_id, "You cannot call yourself.");
                return;
            }
        }
    }

    // Self-call guard for store calls: caller must not be owner or team member (spec §3, rule 5).
    if effective_id_type == "store_id" {
        if let Some(ref sid) = store_id.as_ref().or(callee_id.as_ref()) {
            if let Ok(sid_uuid) = Uuid::parse_str(sid) {
                let is_member: bool = sqlx::query_scalar(
                    r#"SELECT EXISTS(
                        SELECT 1 FROM stores WHERE id = $1 AND user_id = $2
                        UNION
                        SELECT 1 FROM store_team_members WHERE store_id = $1 AND user_id = $2 AND status = 'active'
                    )"#,
                )
                .bind(sid_uuid)
                .bind(Uuid::parse_str(&caller_id).unwrap_or_default())
                .fetch_one(&db_pool)
                .await
                .unwrap_or(false);

                if is_member {
                    send_error(&user_map, &caller_id, "You cannot call your own store.");
                    return;
                }
            }
        }
    }

    // Validate request_description length (spec §3, rule 6; min 15 chars).
    if let Some(ref desc) = request_description {
        if desc.trim().len() < 15 {
            send_error(&user_map, &caller_id, "request_description must be at least 15 characters.");
            return;
        }
    }

    // For store_id calls: only require intent_type and request_description (min 15 chars)
    // All other questionnaire fields are optional and can be sent later via questionnaire_update
    if effective_id_type == "store_id" {
        if intent_type.is_none() || request_description.is_none() {
            warn!(
                "CALL REJECTED (caller={}): intent_type or request_description missing for store call (intent={:?}, desc={:?})",
                caller_id, intent_type, request_description
            );
            send_error(&user_map, &caller_id, "intent_type and request_description are required for store calls.");
            return;
        }
        
        // Validate request_description length (min 15 chars)
        if let Some(ref desc) = request_description {
            if desc.trim().len() < 15 {
                send_error(&user_map, &caller_id, "request_description must be at least 15 characters.");
                return;
            }
        }
    }

    // Save these before the questionnaire builder may consume them via unwrap().
    let raw_intent_type = intent_type.clone();
    let raw_request_description = request_description.clone();

    // Build questionnaire only if we have the core required fields
    let is_store_call = effective_id_type == "store_id";
    let questionnaire = if is_store_call && intent_type.is_some() && request_description.is_some() {
        Some(QuestionnaireData {
            intent_type: intent_type.unwrap(),
            request_description: request_description.unwrap(),
            urgency_level: urgency_level.unwrap_or_else(|| "medium".to_string()), // default value
            is_one_time: is_one_time.unwrap_or(false), // default value
            location_type,
            frequency_type: frequency_type.unwrap_or_else(|| "one_time".to_string()), // default value
            call_request_images: call_request_images.clone(),
            confirmed: questionnaire_confirmed.unwrap_or(false),
        })
    } else {
        None
    };

    let channel_id = Uuid::new_v4().to_string();

    let context = CallSetupContext {
        caller_id: caller_id.clone(),
        initial_callees,
        product_id,
        store_id: store_id.clone(),
        call_type: call_type.clone(),
        call_request: call_request.clone(),
        channel_id: channel_id.clone(),
        questionnaire: questionnaire.clone(),
    };

    call_request_map.insert(channel_id.clone(), call_request.clone());

    let initiation_service = CallInitiationService::new(
        db_pool.clone(),
        redis.clone(),
        config.clone(),
        call_service.clone(),
    );

    if let Err(e) = initiation_service.validate_call_params(&context) {
        send_error(&user_map, &caller_id, &e.message);
        return;
    }

    let recipients = match initiation_service.resolve_recipients(&context).await {
        Ok(r) => r,
        Err(e) => {
            error!("Failed to resolve recipients: {}", e);
            send_error(
                &user_map,
                &caller_id,
                &format!("Failed to resolve recipients: {}", e),
            );
            return;
        }
    };

    // Resolve the store's display name once (used on the IncomingCall payload
    // and push notifications so fanned-out team members see "Call for {storeName}").
    let store_name: Option<String> = if let Some(ref sid) = store_id {
        match Uuid::parse_str(sid) {
            Ok(store_uuid) => sqlx::query_scalar::<_, String>(
                "SELECT name FROM stores WHERE id = $1 AND status = 'active'",
            )
            .bind(store_uuid)
            .fetch_optional(&db_pool)
            .await
            .unwrap_or_else(|e| {
                warn!("Failed to fetch store name for store {}: {}", sid, e);
                None
            }),
            Err(_) => None,
        }
    } else {
        None
    };

    // Check if all recipients are busy — if so, enqueue the call.
    match initiation_service
        .check_and_enqueue_if_needed(&recipients, &context)
        .await
    {
        Ok(Some(queue_id)) => {
            info!("Call queued with queue_id: {}", queue_id);
            let queue_service = crate::services::call_queue_service::CallQueueService::new(
                db_pool.clone(),
                (*config).clone(),
            );
            if let Ok(Some(position_info)) = queue_service
                .get_queue_position(Uuid::parse_str(&queue_id).unwrap())
                .await
            {
                if let Some(sessions) = user_map.get(&caller_id) {
                    let queue_msg = WsOutgoingMessage::QueuePosition {
                        position: position_info.position,
                        total_in_queue: position_info.total_in_queue,
                    };
                    if let Ok(json) = serde_json::to_string(&queue_msg) {
                        for session in sessions.iter() {
                            session.do_send(SendText(json.clone()));
                        }
                    }
                }
            }
            return;
        }
        Ok(None) => {
            info!("No queueing needed, proceeding with call");
        }
        Err(e) => {
            error!("Queue check failed: {}", e);
            send_error(&user_map, &caller_id, &e.to_string());
            return;
        }
    }

    info!(
        "StartCall: caller_id={}, callees={:?}, call_type={}, channel_id={}",
        caller_id, recipients.callee_ids, call_type, channel_id
    );

    if let Err(e) = initiation_service
        .create_call_records(&context, &recipients)
        .await
    {
        error!("Failed to create call records: {}", e);
        send_error(&user_map, &caller_id, "Failed to create call records");
        return;
    }

    let participant_ctx = match initiation_service
        .fetch_participant_profiles(&context, &recipients)
        .await
    {
        Ok(ctx) => ctx,
        Err(e) => {
            error!("Failed to fetch participant profiles: {}", e);
            send_error(
                &user_map,
                &caller_id,
                "Failed to fetch participant profiles",
            );
            return;
        }
    };

    // Notify caller that the call started (ringing) with callee profiles.
    if let Some(sessions) = user_map.get(&caller_id) {
        let caller_token = crate::utils::livekit::LiveKitTokenService::create_token(
            &config.direct_call.livekit_api_key,
            &config.direct_call.livekit_api_secret,
            &caller_id,
            &channel_id,
            Some(3600),
        )
        .ok();

        let call_started = WsOutgoingMessage::CallStarted {
            channel_id: channel_id.clone(),
            status: "ringing".to_string(),
            callee_profiles: participant_ctx.callee_profiles.clone(),
            call_request: call_request.clone(),
            token: caller_token,
            id_type: None,
        };
        if let Ok(json) = serde_json::to_string(&call_started) {
            info!(
                "Sending call_started (ringing) to caller {} ({} session(s), {} callee profile(s))",
                caller_id,
                sessions.len(),
                participant_ctx.callee_profiles.len()
            );
            for session in sessions.iter() {
                session.do_send(SendText(json.clone()));
            }
        }
    }

    let (caller_name, caller_full_name, caller_profile_image_url) =
        match participant_ctx.caller_profile {
            Some(ref profile) => (
                profile.name.clone(),
                profile.full_name.clone(),
                profile.profile_image_url.clone(),
            ),
            None => (None, None, None),
        };

    // FIX: Construct CallNotificationService once per call.  It now holds a
    // shared Arc<ApnsService> internally, so the HTTP/2 pool and JWT cache are
    // reused across all callee notifications within this call.
    let notification_service =
        CallNotificationService::new(db_pool.clone(), redis.clone(), config.clone());

    for callee_id in &recipients.callee_ids {
        let normalized_callee_id = callee_id.to_lowercase().trim().to_string();

        if notification_service
            .is_user_calls_muted(&normalized_callee_id)
            .await
        {
            info!(
                "Callee {} has muted calls, skipping notification",
                normalized_callee_id
            );
            continue;
        }

        let availability_mode = match Uuid::parse_str(&normalized_callee_id) {
            Ok(callee_uuid) => call_settings_service
                .get_call_settings(callee_uuid)
                .await
                .ok()
                .flatten()
                .map(|s| s.availability_mode),
            Err(_) => None,
        };

        // OfflineOnly mode: skip WebSocket/Firebase, enqueue PSTN immediately.
        if availability_mode == Some(CallAvailabilityMode::OfflineOnly) {
            info!(
                "Callee {} has OfflineOnly mode — enqueuing PSTN immediately",
                normalized_callee_id
            );
            let job = PstnFallbackJob {
                channel_id: channel_id.clone(),
                callee_id: normalized_callee_id.clone(),
                caller_id: caller_id.clone(),
                call_uuid: None,
                store_id: recipients
                    .get_store_id(&normalized_callee_id)
                    .or_else(|| recipients.get_store_id(callee_id))
                    .cloned(),
                preferred_sim: None,
            };
            if let Err(e) = pstn_fallback_service.enqueue(job) {
                warn!(
                    "PSTN fallback enqueue failed for OfflineOnly callee {}: {}",
                    normalized_callee_id, e
                );
            }
            continue;
        }

        // Send WebSocket message if callee is connected.
        let sessions = user_map
            .get(&normalized_callee_id)
            .or_else(|| user_map.get(callee_id));

        if let Some(sessions) = sessions {
            info!(
                "Notifying callee {} via WebSocket ({} session(s))",
                normalized_callee_id,
                sessions.len()
            );

            let store_id_for_incoming = recipients
                .get_store_id(&normalized_callee_id)
                .or_else(|| recipients.get_store_id(callee_id))
                .cloned();

            let (intent, desc, urgency, one_time, location, frequency, cri) =
                if let Some(ref q) = questionnaire {
                    (
                        Some(q.intent_type.clone()),
                        Some(q.request_description.clone()),
                        Some(q.urgency_level.clone()),
                        Some(q.is_one_time),
                        q.location_type.clone(),
                        Some(q.frequency_type.clone()),
                        q.call_request_images.clone(),
                    )
                } else {
                    (None, None, None, None, None, None, None)
                };

            let ws_livekit_token = crate::utils::livekit::LiveKitTokenService::create_token(
                &config.direct_call.livekit_api_key,
                &config.direct_call.livekit_api_secret,
                &normalized_callee_id,
                &channel_id,
                Some(3600),
            )
            .ok();

            let incoming_call = WsOutgoingMessage::IncomingCall {
                caller_id: caller_id.clone(),
                caller_name: caller_name.clone(),
                caller_full_name: caller_full_name.clone(),
                caller_profile_image_url: caller_profile_image_url.clone(),
                call_type: call_type.clone(),
                channel_id: channel_id.clone(),
                status: "ringing".to_string(),
                token: ws_livekit_token,
                call_request: call_request.clone(),
                store_id: store_id_for_incoming,
                store_name: store_name.clone(),
                intent_type: intent,
                request_description: desc,
                urgency_level: urgency,
                is_one_time: one_time,
                location_type: location,
                frequency_type: frequency,
                call_request_images: cri,
            };

            if let Ok(json) = serde_json::to_string(&incoming_call) {
                for session in sessions.iter() {
                    session.do_send(SendText(json.clone()));
                }
            }

            // Always also send a VoIP push even when the callee is connected via
            // WebSocket — the device may lock between now and the user responding,
            // and the push is what triggers the native CallKit UI in that case.
            info!(
                "Callee {} is online via WebSocket; also sending push as lock-screen fallback.",
                normalized_callee_id
            );
        } else {
            info!(
                "Callee {} not connected via WebSocket — checking offline_calls_enabled.",
                normalized_callee_id
            );

            let offline_calls_enabled = match Uuid::parse_str(&normalized_callee_id) {
                Ok(callee_uuid) => call_settings_service
                    .get_call_settings(callee_uuid)
                    .await
                    .ok()
                    .flatten()
                    .map(|s| s.offline_calls_enabled)
                    .unwrap_or(false),
                Err(_) => {
                    warn!(
                        "Failed to parse callee_id as UUID: {}",
                        normalized_callee_id
                    );
                    false
                }
            };

            if offline_calls_enabled {
                info!(
                    "Callee {} has offline_calls_enabled=true — showing offline call option.",
                    normalized_callee_id
                );

                if let Some(sessions) = user_map.get(&caller_id) {
                    let offline_call_msg = WsOutgoingMessage::OfflineCallAvailable {
                        channel_id: channel_id.clone(),
                        callee_id: normalized_callee_id.clone(),
                        message: "This person is not available. \
                                  You can call them using an offline call."
                            .to_string(),
                    };
                    if let Ok(json) = serde_json::to_string(&offline_call_msg) {
                        for session in sessions.iter() {
                            session.do_send(SendText(json.clone()));
                        }
                    }
                }
                // Still fall through to send push — the VoIP/FCM push wakes the device.
            } else {
                info!(
                    "Callee {} is offline (offline_calls_enabled=false) \
                     — still sending VoIP/FCM push to wake device.",
                    normalized_callee_id
                );
            }
        }

        // Send push notification (APNs VoIP for iOS, FCM for Android).
        // Runs for ALL callees regardless of WebSocket connection status.
        info!(
            "🚀 Preparing push notification for callee {} (channel: {}, caller: {})",
            normalized_callee_id, channel_id, caller_id
        );

        let store_id_for_notification = recipients
            .get_store_id(&normalized_callee_id)
            .or_else(|| recipients.get_store_id(callee_id))
            .cloned();

        let notification_data = CallNotificationData {
            callee_id: normalized_callee_id.clone(),
            caller_id: caller_id.clone(),
            caller_name: caller_name.clone(),
            caller_full_name: caller_full_name.clone(),
            caller_profile_image_url: caller_profile_image_url.clone(),
            call_type: call_type.clone(),
            channel_id: channel_id.clone(),
            call_request: call_request.clone(),
            store_id: store_id_for_notification.clone(),
            store_name: store_name.clone(),
            questionnaire: questionnaire.clone(),
            call_ui_type: Some(if store_id_for_notification.is_some() {
                "store".to_string()
            } else {
                "direct".to_string()
            }),
            call_uuid: None,
            token: None,
            // For store calls these come from the questionnaire; for direct calls they
            // are passed directly from the StartCall message.
            intent_type: questionnaire
                .as_ref()
                .map(|q| q.intent_type.clone())
                .or_else(|| raw_intent_type.clone()),
            request_description: questionnaire
                .as_ref()
                .map(|q| q.request_description.clone())
                .or_else(|| raw_request_description.clone()),
        };

        let notif_service = notification_service.clone();
        info!(
            "🔥 Spawning async task to send notification for callee: {}",
            normalized_callee_id
        );
        actix_rt::spawn(async move {
            info!(
                "📲 Sending push notification for callee: {}",
                notification_data.callee_id
            );
            notif_service
                .send_firebase_call_notification(&notification_data)
                .await;
            info!(
                "✅ Push notification sent for callee: {}",
                notification_data.callee_id
            );
        });
    }

    // Schedule call timeout with optional PSTN fallback.
    let timeout_service = CallTimeoutService::new(db_pool.clone(), call_service.clone())
        .with_pstn_fallback(pstn_fallback_service.clone());
    timeout_service.schedule_timeout(
        channel_id.clone(),
        caller_id.clone(),
        recipients.callee_ids.clone(),
        CALL_TIMEOUT_SECONDS,
    );

    // Spawn timeout notification task.
    let user_map_timeout = user_map.clone();
    let call_request_map_timeout = call_request_map.clone();
    let channel_id_timeout = channel_id.clone();
    let caller_id_timeout = caller_id.clone();
    let db_pool_timeout = db_pool.clone();
    let call_service_timeout = call_service.clone();
    let pstn_fallback_service_timeout = pstn_fallback_service.clone();
    let notification_service_timeout = notification_service.clone();

    actix_rt::spawn(async move {
        tokio::time::sleep(tokio::time::Duration::from_secs(CALL_TIMEOUT_SECONDS)).await;

        // Only send CallEnded if the call is still ringing (not accepted).
        let current_calls_result: Result<Vec<_>, _> = sqlx::query_as!(
            crate::models::call::call::Call,
            r#"
            SELECT id, caller_id, callee_id, call_type, channel_id, token, status, store_id,
                   intent_type as "intent_type: _", request_description, urgency_level as "urgency_level: _",
                   is_one_time, location_type as "location_type: _", frequency_type as "frequency_type: _",
                   questionnaire_confirmed, created_at
            FROM calls
            WHERE channel_id = $1
            "#,
            channel_id_timeout
        )
        .fetch_all(&db_pool_timeout)
        .await;

        let current_calls = match current_calls_result {
            Ok(c) => c,
            Err(e) => {
                warn!(
                    "Timeout task: Failed to check call status for channel {}: {} — skipping",
                    channel_id_timeout, e
                );
                return;
            }
        };

        if current_calls.is_empty() {
            info!(
                "Timeout task: call for channel {} no longer exists — skipping",
                channel_id_timeout
            );
            call_request_map_timeout.remove(&channel_id_timeout);
            return;
        }

        let already_accepted = current_calls.iter().any(|c| c.status == "accepted");
        if already_accepted {
            info!(
                "Timeout task: call {} was accepted — skipping timeout notification",
                channel_id_timeout
            );
            call_request_map_timeout.remove(&channel_id_timeout);
            return;
        }

        let timeout_service_for_task =
            CallTimeoutService::new(db_pool_timeout.clone(), call_service_timeout.clone())
                .with_pstn_fallback(pstn_fallback_service_timeout.clone());

        let timeout_ctx = match timeout_service_for_task
            .get_timeout_context(&channel_id_timeout)
            .await
        {
            Ok(ctx) => ctx,
            Err(e) => {
                warn!(
                    "Timeout task: Failed to get timeout context for channel {}: {} — skipping",
                    channel_id_timeout, e
                );
                call_request_map_timeout.remove(&channel_id_timeout);
                return;
            }
        };

        for participant_id in &timeout_ctx.participants {
            if let Some(sessions) = user_map_timeout.get(participant_id) {
                let call_ended = WsOutgoingMessage::CallEnded {
                    channel_id: channel_id_timeout.clone(),
                    ended_by: "system".to_string(),
                    reason: Some("timeout".to_string()),
                };
                if let Ok(json) = serde_json::to_string(&call_ended) {
                    info!(
                        "Timeout task: sending CallEnded to participant {}",
                        participant_id
                    );
                    for session in sessions.iter() {
                        session.do_send(SendText(json.clone()));
                    }
                }
            }
        }

        let callee_ids_for_missed: Vec<String> = timeout_ctx
            .participants
            .iter()
            .filter(|id| id.as_str() != caller_id_timeout.as_str())
            .cloned()
            .collect();

        notification_service_timeout
            .send_missed_call_notification(
                &caller_id_timeout,
                &callee_ids_for_missed,
                &channel_id_timeout,
            )
            .await;

        call_request_map_timeout.remove(&channel_id_timeout);
    });
}

/// Send an error WebSocket message to a user.
fn send_error(user_map: &UserConnMap, user_id: &str, message: &str) {
    send_terminal_error(user_map, user_id, None, message)
}

/// Like `send_error`, but with a stable machine-readable `code` the client
/// can switch on (e.g. "contact_is_on_app") rather than pattern-matching the
/// human-readable message.
pub(crate) fn send_terminal_error(
    user_map: &UserConnMap,
    user_id: &str,
    code: Option<&str>,
    message: &str,
) {
    if let Some(sessions) = user_map.get(user_id) {
        let err = WsOutgoingMessage::Error {
            message: message.to_string(),
            code: code.map(str::to_string),
        };
        if let Ok(json) = serde_json::to_string(&err) {
            for session in sessions.iter() {
                session.do_send(SendText(json.clone()));
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Bulk dispatch entry point (category_id / keyword_id)
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
async fn handle_bulk_dispatch(
    caller_id: String,
    id_type: String,
    callee_id: Option<String>,
    product_id: Option<i32>,    // legacy alias for category_id
    legacy_keyword_id: Option<i32>,
    call_type: String,
    intent_type: Option<String>,
    request_description: Option<String>,
    urgency_level: Option<String>,
    is_one_time: Option<bool>,
    location_type: Option<String>,
    frequency_type: Option<String>,
    call_request_images: Option<Vec<String>>,
    questionnaire_confirmed: Option<bool>,
    caller_latitude: Option<f64>,
    caller_longitude: Option<f64>,
    requires_escrow: bool,
    db_pool: DbPool,
    config: Arc<Config>,
    user_map: UserConnMap,
    signal_map: BulkDispatchSignalMap,
    notification_service: Arc<CallNotificationService>,
) {
    // ---- Validate questionnaire (required for bulk, spec §3 rule 6) ----
    let desc = match request_description.as_deref() {
        Some(d) if d.trim().len() >= 15 => d.to_string(),
        Some(_) => {
            send_error(&user_map, &caller_id, "request_description must be at least 15 characters.");
            return;
        }
        None => {
            send_error(&user_map, &caller_id, "request_description is required for category/keyword calls.");
            return;
        }
    };
    
    let intent = match intent_type {
        Some(ref it) => it.clone(),
        None => {
            send_error(&user_map, &caller_id, "intent_type is required.");
            return;
        }
    };
    
    if questionnaire_confirmed != Some(true) {
        send_error(&user_map, &caller_id, "questionnaire_confirmed must be true.");
        return;
    }

    // Build questionnaire data
    let questionnaire = crate::models::call::QuestionnaireData {
        intent_type: intent,
        request_description: desc.clone(),
        urgency_level: urgency_level.clone().unwrap_or_else(|| "somewhat_urgent".to_string()),
        is_one_time: is_one_time.unwrap_or(false),
        location_type: location_type.clone(),
        frequency_type: frequency_type.clone().unwrap_or_else(|| "once".to_string()),
        call_request_images: call_request_images.clone(),
        confirmed: true,
    };

    // ---- Resolve the target id ----
    let raw_callee_id: String = if let Some(ref cid) = callee_id {
        cid.clone()
    } else if id_type == "category_id" {
        match product_id {
            Some(pid) => pid.to_string(),
            None => {
                send_error(&user_map, &caller_id, "callee_id (category id) is required.");
                return;
            }
        }
    } else {
        match legacy_keyword_id {
            Some(kid) => kid.to_string(),
            None => {
                send_error(&user_map, &caller_id, "callee_id (keyword id) is required.");
                return;
            }
        }
    };

    // Generate channel_id
    let channel_id = Uuid::new_v4().to_string();

    // ---- Use Sequential Routing for keyword calls ----
    // DISABLED: Sequential routing not ready for production yet
    // TODO: Re-enable after testing
    if false && id_type == "keyword_id" {
        info!("🎯 Using SEQUENTIAL ROUTING for keyword call: {}", raw_callee_id);
        
        // Parse keyword ID
        let keyword_uuid = match Uuid::parse_str(&raw_callee_id) {
            Ok(u) => u,
            Err(_) => {
                // Try parsing as integer (legacy keyword_id)
                match raw_callee_id.parse::<i32>() {
                    Ok(kid) => {
                        // Look up UUID from legacy keyword_id
                        match sqlx::query_scalar::<_, Uuid>(
                            "SELECT id FROM keywords WHERE keyword_id = $1"
                        )
                        .bind(kid)
                        .fetch_optional(&db_pool)
                        .await
                        {
                            Ok(Some(uuid)) => uuid,
                            Ok(None) => {
                                send_error(&user_map, &caller_id, "Keyword not found.");
                                return;
                            }
                            Err(e) => {
                                error!("Failed to resolve keyword_id: {}", e);
                                send_error(&user_map, &caller_id, "Failed to resolve keyword.");
                                return;
                            }
                        }
                    }
                    Err(_) => {
                        send_error(&user_map, &caller_id, "Invalid keyword ID format.");
                        return;
                    }
                }
            }
        };

        // Check keyword exists
        let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM keywords WHERE id = $1)")
            .bind(keyword_uuid)
            .fetch_one(&db_pool)
            .await
            .unwrap_or(false);
        
        if !exists {
            send_error(&user_map, &caller_id, "Keyword not found.");
            return;
        }

        // Parse caller_id as UUID
        let customer_uuid = match Uuid::parse_str(&caller_id) {
            Ok(uuid) => uuid,
            Err(e) => {
                error!("Invalid caller_id format: {}", e);
                send_error(&user_map, &caller_id, "Invalid customer ID.");
                return;
            }
        };

        // Create sequential routing service
        use crate::services::call::SequentialRoutingService;
        use crate::services::call_service::CallService;
        let redis_arc = Arc::new(redis::Client::open(config.redis.url.as_str()).unwrap());
        let call_service = Arc::new(CallService::new(Arc::new(db_pool.clone()), redis_arc.clone()));
        let sequential_service = SequentialRoutingService::new(
            db_pool.clone(),
            redis_arc,
            config.clone(),
            call_service,
        );

        // Start sequential routing
        match sequential_service
            .start_routing(
                customer_uuid,
                channel_id.clone(),
                Some(keyword_uuid.to_string().parse().unwrap_or(0)), // TODO: Fix this
                None,
                &questionnaire,
            )
            .await
        {
            Ok(session) => {
                info!("Sequential routing session created: {}", session.id);

                // Notify caller that search has started
                if let Some(sessions) = user_map.get(&caller_id) {
                    let queue_size = sqlx::query_scalar::<_, i64>(
                        "SELECT COUNT(*) FROM vendor_queue WHERE routing_session_id = $1"
                    )
                    .bind(session.id)
                    .fetch_one(&db_pool)
                    .await
                    .unwrap_or(0);

                    let search_started = WsOutgoingMessage::VendorSearchStarted {
                        channel_id: channel_id.clone(),
                        message: "Searching for available vendors...".to_string(),
                        total_vendors: queue_size as i32,
                    };

                    if let Ok(json) = serde_json::to_string(&search_started) {
                        for ws_session in sessions.iter() {
                            ws_session.do_send(SendText(json.clone()));
                        }
                    }
                }

                // Start ringing first vendor
                if let Err(e) = sequential_service
                    .ring_next_vendor(session.id, &channel_id, user_map.clone())
                    .await
                {
                    error!("Failed to ring first vendor: {}", e);
                    send_error(&user_map, &caller_id, "Failed to start calling vendors.");
                }
            }
            Err(e) => {
                error!("Failed to start sequential routing: {}", e);
                send_error(&user_map, &caller_id, &format!("Failed to start call: {}", e));
            }
        }
        return;
    }

    // ---- Fall back to old bulk dispatch for category calls ----
    info!("🎯 Using OLD BULK DISPATCH for category call");
    
    let pool_cap = config.direct_call.bulk_dispatch_pool_cap;

    let candidates = if id_type == "keyword_id" {
        let kw_uuid = match Uuid::parse_str(&raw_callee_id) {
            Ok(u) => u,
            Err(_) => {
                send_error(&user_map, &caller_id, "callee_id is not a valid keyword UUID.");
                return;
            }
        };
        let exists: bool = sqlx::query_scalar("SELECT EXISTS(SELECT 1 FROM keywords WHERE id = $1)")
            .bind(kw_uuid)
            .fetch_one(&db_pool)
            .await
            .unwrap_or(false);
        if !exists {
            send_error(&user_map, &caller_id, "keyword not found.");
            return;
        }
        match build_keyword_candidates(&db_pool, kw_uuid, &desc, pool_cap, caller_latitude, caller_longitude, requires_escrow, &user_map).await {
            Ok(c) => c,
            Err(e) => {
                error!("Failed to build keyword candidates: {}", e);
                send_error(&user_map, &caller_id, "Failed to find vendors for this keyword.");
                return;
            }
        }
    } else {
        let cat_id: i32 = match raw_callee_id.parse() {
            Ok(n) => n,
            Err(_) => {
                send_error(&user_map, &caller_id, "callee_id is not a valid category integer id.");
                return;
            }
        };
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM store_category_mappings WHERE id = $1)",
        )
        .bind(cat_id)
        .fetch_one(&db_pool)
        .await
        .unwrap_or(false);
        if !exists {
            send_error(&user_map, &caller_id, "category not found.");
            return;
        }
        match build_category_candidates(&db_pool, cat_id, &desc, pool_cap, caller_latitude, caller_longitude, requires_escrow, &user_map).await {
            Ok(c) => c,
            Err(e) => {
                error!("Failed to build category candidates: {}", e);
                send_error(&user_map, &caller_id, "Failed to find vendors for this category.");
                return;
            }
        }
    };

    // ---- Insert single call row ----
    let queue_json = serde_json::to_value(&candidates).unwrap_or(serde_json::Value::Array(vec![]));

    // Build the kind-specific column values.
    let callee_keyword_id: Option<Uuid> = if id_type == "keyword_id" {
        Uuid::parse_str(&raw_callee_id).ok()
    } else {
        None
    };
    let callee_category_id: Option<i32> = if id_type == "category_id" {
        raw_callee_id.parse().ok()
    } else {
        None
    };

    let insert_result = sqlx::query(
        r#"INSERT INTO calls
            (caller_id, callee_id, call_type, channel_id, token, status,
             id_type, call_ui_type, callee_category_id, callee_keyword_id,
             dispatch_queue, attempt_history, current_attempt_index)
           VALUES ($1, $2, $3, $4, '', 'ringing',
                   $5, 'store', $6, $7,
                   $8, '[]'::jsonb, 0)"#,
    )
    .bind(&caller_id)
    .bind(&raw_callee_id)
    .bind(&call_type)
    .bind(&channel_id)
    .bind(&id_type)
    .bind(callee_category_id)
    .bind(callee_keyword_id)
    .bind(queue_json)
    .execute(&db_pool)
    .await;

    if let Err(e) = insert_result {
        error!("Failed to insert bulk dispatch call row: {}", e);
        send_error(&user_map, &caller_id, "Failed to create call record.");
        return;
    }

    // Fetch caller profile for vendor notifications.
    let profile_service = CallProfileService::new(db_pool.clone(), config.clone());
    let caller_profile = profile_service.fetch_user_profile(&caller_id).await.ok();
    let (caller_name, caller_full_name, caller_profile_image_url) = caller_profile
        .map(|p| (p.name, p.full_name, p.profile_image_url))
        .unwrap_or((None, None, None));

    // ---- Create signal channel and register in map ----
    let (tx, rx) = mpsc::unbounded_channel::<BulkSignal>();
    signal_map.insert(channel_id.clone(), tx);

    let ctx = BulkCallContext {
        channel_id: channel_id.clone(),
        caller_id: caller_id.clone(),
        call_type,
        id_type,
        callee_id: raw_callee_id,
        intent_type: questionnaire.intent_type.into(),
        request_description: Some(desc),
        urgency_level: Some(questionnaire.urgency_level),
        is_one_time: Some(questionnaire.is_one_time),
        location_type: questionnaire.location_type,
        frequency_type: Some(questionnaire.frequency_type),
        call_request_images,
        caller_name,
        caller_full_name,
        caller_profile_image_url,
    };

    // ---- Spawn the dispatch loop ----
    actix_rt::spawn(run_bulk_dispatch(
        rx,
        candidates,
        ctx,
        db_pool,
        config,
        user_map,
        signal_map,
        notification_service,
    ));
}
use crate::config::Config;
use crate::db::DbPool;
use crate::models::call::call::{
    CallFrequencyType, CallIntentType, CallLocationType, CallUrgencyLevel,
};
use crate::models::call::{CallNotificationData, CallTerminationContext, QuestionnaireData};
use crate::services::call::notification::CallNotificationService;
use crate::services::call_queue_service::CallQueueService;
use crate::services::call_routing_service::CallRoutingService;
use crate::services::call_service::CallService;
use crate::services::call_settings_service::CallSettingsService;
use log::{info, warn};
use std::collections::HashSet;
use std::sync::Arc;
use uuid::Uuid;

// Import WS primitives to notify online users when a queued call is dequeued
use crate::handlers::ws_handler::{SendText, UserConnMap, WsOutgoingMessage};

/// Service for handling call termination and cleanup
pub struct CallTerminationService {
    db_pool: DbPool,
    config: Arc<Config>,
    call_service: Arc<CallService>,
    /// Optional context for sending live WS + push notifications when dequeuing
    notification_ctx: Option<NotificationContext>,
}

/// Context required to notify participants when a queued call is dequeued
#[derive(Clone)]
pub struct NotificationContext {
    pub user_map: UserConnMap,
    pub redis: Arc<redis::Client>,
}

impl CallTerminationService {
    pub fn new(db_pool: DbPool, config: Arc<Config>, call_service: Arc<CallService>) -> Self {
        Self {
            db_pool,
            config,
            call_service,
            notification_ctx: None,
        }
    }

    /// Attach WS + Redis context so that dequeued calls ring properly
    pub fn with_notification_context(mut self, ctx: NotificationContext) -> Self {
        self.notification_ctx = Some(ctx);
        self
    }

    /// End a call and return termination context
    pub async fn end_call(
        &self,
        channel_id: &str,
        ended_by: &str,
    ) -> Result<CallTerminationContext, Box<dyn std::error::Error + Send + Sync>> {
        // Fetch current call state before ending
        let current_calls = self.fetch_channel_calls(channel_id).await?;

        if current_calls.is_empty() {
            return Err("No calls found for channel_id".into());
        }

        // Log the current call state before ending
        let call_states: Vec<&str> = current_calls.iter().map(|c| c.status.as_str()).collect();
        info!(
            "Ending call in channel {} - current states: {:?}, ended_by: {}",
            channel_id, call_states, ended_by
        );

        // Collect all unique participant IDs before updating
        let mut participant_ids: HashSet<String> = HashSet::new();
        let caller_id = &current_calls[0].caller_id;
        participant_ids.insert(caller_id.clone());

        for call in &current_calls {
            participant_ids.insert(call.callee_id.clone());
        }

        // Verify that the user ending the call is actually a participant
        if !participant_ids.contains(ended_by) {
            warn!(
                "User {} attempted to end call {} but is not a participant. Participants: {:?}",
                ended_by, channel_id, participant_ids
            );
            // Still allow it for now, but log the warning
        }

        // Update call status in DB to "ended"
        self.call_service
            .update_call_status(channel_id, "ended")
            .await?;

        let participants: Vec<String> = participant_ids.into_iter().collect();

        info!(
            "Call ended by {} in channel {} - {} participant(s): {:?}",
            ended_by,
            channel_id,
            participants.len(),
            participants
        );

        // Process call queue for stores involved in this call
        self.process_queue_for_stores(&current_calls).await;

        Ok(CallTerminationContext {
            channel_id: channel_id.to_string(),
            ended_by: ended_by.to_string(),
            participants,
        })
    }

    /// Fetch all calls for a channel
    async fn fetch_channel_calls(
        &self,
        channel_id: &str,
    ) -> Result<Vec<crate::models::call::call::Call>, Box<dyn std::error::Error + Send + Sync>>
    {
        let calls = sqlx::query_as!(
            crate::models::call::call::Call,
            r#"
            SELECT id, caller_id, callee_id, call_type, channel_id, token, status, store_id,
                   intent_type as "intent_type: _", request_description, urgency_level as "urgency_level: _",
                   is_one_time, location_type as "location_type: _", frequency_type as "frequency_type: _",
                   questionnaire_confirmed, created_at
            FROM calls
            WHERE channel_id = $1
            "#,
            channel_id
        )
        .fetch_all(&self.db_pool)
        .await?;

        Ok(calls)
    }

    /// Process call queue for stores involved in the terminated call
    async fn process_queue_for_stores(&self, calls: &[crate::models::call::call::Call]) {
        // Get unique store IDs from calls
        let store_ids: Vec<String> = calls
            .iter()
            .filter_map(|c| c.store_id.clone())
            .collect::<HashSet<String>>()
            .into_iter()
            .collect();

        if store_ids.is_empty() {
            return;
        }

        let queue_service = CallQueueService::new(self.db_pool.clone(), (*self.config).clone());
        let settings_service =
            CallSettingsService::new(self.db_pool.clone(), (*self.config).clone());

        for store_id_str in store_ids {
            let store_id_uuid = match Uuid::parse_str(&store_id_str) {
                Ok(uuid) => uuid,
                Err(e) => {
                    warn!("Invalid store_id format {}: {}", store_id_str, e);
                    continue;
                }
            };

            let store_name: Option<String> = sqlx::query_scalar::<_, String>(
                "SELECT name FROM stores WHERE id = $1 AND status = 'active'",
            )
            .bind(store_id_uuid)
            .fetch_optional(&self.db_pool)
            .await
            .unwrap_or(None);

            // Get store owner's call settings
            let store_owner_id =
                match crate::utils::ws::get_store_owner_id_from_uuid(&self.db_pool, store_id_uuid)
                    .await
                {
                    Ok(owner_id) => owner_id.to_string(),
                    Err(e) => {
                        warn!("Failed to get store owner for {}: {}", store_id_str, e);
                        continue;
                    }
                };

            let settings = match settings_service
                .get_call_settings(Uuid::parse_str(&store_owner_id).unwrap_or_else(|_| Uuid::nil()))
                .await
            {
                Ok(Some(s)) => s,
                _ => continue,
            };

            if !settings.call_waiting_enabled {
                continue;
            }

            // Get next call from queue
            let queue_entry = match queue_service.get_next_queued_call(store_id_uuid).await {
                Ok(Some(entry)) => entry,
                _ => continue,
            };

            info!(
                "Found queued call for store_id: {}, queue_id: {}, caller_id: {}",
                store_id_str, queue_entry.id, queue_entry.caller_id
            );

            // Determine which team member should receive this call
            let routing_service =
                CallRoutingService::new(self.db_pool.clone(), (*self.config).clone());

            let target_recipients = if let Some(intent) = queue_entry.intent_type {
                // Get routed team members for this intent
                match routing_service
                    .get_routed_team_member_user_ids(store_id_uuid, intent)
                    .await
                {
                    Ok(user_ids) if !user_ids.is_empty() => {
                        user_ids.into_iter().map(|id| id.to_string()).collect()
                    }
                    _ => vec![store_owner_id.clone()],
                }
            } else {
                vec![store_owner_id.clone()]
            };

            // Find an available recipient (not busy)
            let mut available_recipient = None;
            for recipient_id in &target_recipients {
                match queue_service.is_user_busy(recipient_id).await {
                    Ok(false) => {
                        available_recipient = Some(recipient_id.clone());
                        break;
                    }
                    _ => continue,
                }
            }

            if let Some(callee_id) = available_recipient {
                // Generate channel_id for this queued call
                let queue_channel_id = Uuid::new_v4().to_string();

                // Update queue entry status to "connecting"
                if let Err(e) = queue_service
                    .connect_queued_call(queue_entry.id, &callee_id, &queue_channel_id)
                    .await
                {
                    warn!("Failed to connect queued call {}: {}", queue_entry.id, e);
                    continue;
                }

                info!(
                    "Connected queued call {} to callee {} for store {}",
                    queue_entry.id, callee_id, store_id_str
                );

                // Build questionnaire data from queue entry
                let (intent_opt, desc_opt, urgency_opt, one_time_opt, location_opt, frequency_opt) = (
                    queue_entry.intent_type.map(|i| match i {
                        CallIntentType::BrowsingInquiry => "browsing_inquiry",
                        CallIntentType::ReadyToBuy => "ready_to_buy",
                        CallIntentType::Enquiry => "enquiry",
                    }),
                    queue_entry.request_description.as_deref(),
                    queue_entry.urgency_level.map(|u| match u {
                        CallUrgencyLevel::VeryUrgent => "very_urgent",
                        CallUrgencyLevel::SomewhatUrgent => "somewhat_urgent",
                        CallUrgencyLevel::NotUrgent => "not_urgent",
                    }),
                    queue_entry.is_one_time,
                    queue_entry.location_type.map(|l| match l {
                        CallLocationType::Home => "home",
                        CallLocationType::Office => "office",
                        CallLocationType::Other => "other",
                    }),
                    queue_entry.frequency_type.map(|f| match f {
                        CallFrequencyType::Once => "once",
                        CallFrequencyType::Occasionally => "occasionally",
                        CallFrequencyType::VeryOften => "very_often",
                    }),
                );

                // --- FIX: Create call record in database ---
                let call_insert_result = self
                    .call_service
                    .insert_call(
                        &queue_entry.caller_id,
                        &callee_id,
                        "audio",
                        &queue_channel_id,
                        "",
                        Some(&store_id_str),
                        intent_opt,
                        desc_opt,
                        urgency_opt,
                        one_time_opt,
                        location_opt,
                        frequency_opt,
                        true, // questionnaire_confirmed
                    )
                    .await;

                match call_insert_result {
                    Ok(_) => {
                        // --- FIX: Update status to "ringing" immediately after insert ---
                        if let Err(e) = self
                            .call_service
                            .update_call_status(&queue_channel_id, "ringing")
                            .await
                        {
                            warn!(
                                "Failed to set queued call {} to ringing: {}",
                                queue_channel_id, e
                            );
                        }
                    }
                    Err(e) => {
                        warn!("Failed to insert queued call record: {}", e);
                        continue;
                    }
                }

                // --- FIX: Notify the callee (WS if online, Firebase if not) ---
                // Build questionnaire for the notification
                let questionnaire_for_notif = intent_opt.map(|it| QuestionnaireData {
                    intent_type: it.to_string(),
                    request_description: desc_opt.unwrap_or("").to_string(),
                    urgency_level: urgency_opt.unwrap_or("not_urgent").to_string(),
                    is_one_time: one_time_opt.unwrap_or(false),
                    location_type: Some(location_opt.unwrap_or("other").to_string()),
                    frequency_type: frequency_opt.unwrap_or("once").to_string(),
                    call_request_images: None,
                    confirmed: true,
                });

                // Try WS notification first
                let callee_online = if let Some(ref ctx) = self.notification_ctx {
                    if let Some(callee_addr) = ctx.user_map.get(&callee_id) {
                        let (intent_ws, desc_ws, urgency_ws, one_time_ws, location_ws, frequency_ws, call_request_images_ws) =
                            if let Some(ref q) = questionnaire_for_notif {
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

                        let incoming = WsOutgoingMessage::IncomingCall {
                            caller_id: queue_entry.caller_id.clone(),
                            caller_name: None,
                            caller_full_name: None,
                            caller_profile_image_url: None,
                            call_type: "audio".to_string(),
                            channel_id: queue_channel_id.clone(),
                            status: "ringing".to_string(),
                            token: None,
                            call_request: None,
                            store_id: Some(store_id_str.clone()),
                            store_name: store_name.clone(),
                            intent_type: intent_ws,
                            request_description: desc_ws,
                            urgency_level: urgency_ws,
                            is_one_time: one_time_ws,
                            location_type: location_ws,
                            frequency_type: frequency_ws,
                            call_request_images: None,
                        };
                        if let Ok(json) = serde_json::to_string(&incoming) {
                            for addr in callee_addr.iter() {
                                addr.do_send(SendText(json.clone()));
                            }
                            info!(
                                "Sent IncomingCall (from queue) to online callee {} ({} session(s), channel: {})",
                                callee_id, callee_addr.len(), queue_channel_id
                            );
                        }
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };

                // Send push notification regardless of WS status (callee may have app in background)
                if let Some(ref ctx) = self.notification_ctx {
                    let notification_data = CallNotificationData {
                        callee_id: callee_id.clone(),
                        caller_id: queue_entry.caller_id.clone(),
                        caller_name: None,
                        caller_full_name: None,
                        caller_profile_image_url: None,
                        call_type: "audio".to_string(),
                        channel_id: queue_channel_id.clone(),
                        call_request: None,
                        store_id: Some(store_id_str.clone()),
                        store_name: store_name.clone(),
                        intent_type: questionnaire_for_notif.as_ref().map(|q| q.intent_type.clone()),
                        request_description: questionnaire_for_notif.as_ref().map(|q| q.request_description.clone()),
                        questionnaire: questionnaire_for_notif.clone(),
                        call_ui_type: Some("store".to_string()),
                        call_uuid: None,
                        token: None,
                    };

                    let notif_service = CallNotificationService::new(
                        self.db_pool.clone(),
                        ctx.redis.clone(),
                        self.config.clone(),
                    );
                    notif_service
                        .send_firebase_call_notification(&notification_data)
                        .await;
                    info!(
                        "Sent Firebase/APNs notification for queued call to callee {} (online WS: {})",
                        callee_id, callee_online
                    );
                }

                // --- FIX: Notify the caller that their queued call is now ringing ---
                if let Some(ref ctx) = self.notification_ctx {
                    if let Some(caller_sessions) = ctx.user_map.get(&queue_entry.caller_id) {
                        // Generate LiveKit token for caller
                        let caller_token = crate::utils::livekit::LiveKitTokenService::create_token(
                            &self.config.direct_call.livekit_api_key,
                            &self.config.direct_call.livekit_api_secret,
                            &queue_entry.caller_id,
                            &queue_channel_id,
                            Some(3600),
                        )
                        .ok();

                        let queue_connected = WsOutgoingMessage::CallStarted {
                            channel_id: queue_channel_id.clone(),
                            status: "ringing".to_string(),
                            callee_profiles: vec![],
                            call_request: None,
                            token: caller_token,
                            id_type: None,
                        };
                        if let Ok(json) = serde_json::to_string(&queue_connected) {
                            for addr in caller_sessions.iter() {
                                addr.do_send(SendText(json.clone()));
                            }
                            info!(
                                "Sent CallStarted (ringing, dequeued) to caller {} ({} session(s), channel: {})",
                                queue_entry.caller_id, caller_sessions.len(), queue_channel_id
                            );
                        }
                    }
                }
            } else {
                info!(
                    "No available recipients for queued call {} in store {}",
                    queue_entry.id, store_id_str
                );
            }
        }
    }
}

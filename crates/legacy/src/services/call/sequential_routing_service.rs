use crate::config::Config;
use crate::db::DbPool;
use crate::errors::AppError;
use crate::handlers::ws_handler::{SendText, UserConnMap, WsOutgoingMessage};
use crate::models::call::routing_session::{RoutingSession, SessionStatus, VendorStatus};
use crate::models::call::{CallNotificationData, QuestionnaireData};
use crate::services::call::notification::CallNotificationService;
use crate::services::call::recipient_resolver::RecipientResolverService;
use crate::services::call::routing_session_service::RoutingSessionService;
use crate::services::call::vendor_queue_service::VendorQueueService;
use crate::services::call_service::CallService;
use log::{error, info, warn};
use redis::Client as RedisClient;
use std::sync::Arc;
use tokio::time::{sleep, Duration};
use uuid::Uuid;

/// Sequential routing timeout per vendor (25 seconds — matches the older
/// bulk-dispatch path's `bulk_dispatch_vendor_timeout_secs` default, so a
/// vendor gets the same ring window regardless of which call flow reaches
/// them). Originally 15s, which was too short for a real person to notice
/// the ring, unlock their phone, and accept — confirmed live 2026-08-24.
pub const SEQUENTIAL_TIMEOUT_SECONDS: u64 = 25;

#[derive(Clone)]
pub struct SequentialRoutingService {
    db_pool: DbPool,
    redis: Arc<RedisClient>,
    config: Arc<Config>,
    pub session_service: RoutingSessionService,
    pub queue_service: VendorQueueService,
    notification_service: CallNotificationService,
    call_service: Arc<CallService>,
}

impl SequentialRoutingService {
    pub fn new(
        db_pool: DbPool,
        redis: Arc<RedisClient>,
        config: Arc<Config>,
        call_service: Arc<CallService>,
    ) -> Self {
        let session_service = RoutingSessionService::new(db_pool.clone(), (*config).clone());
        let queue_service = VendorQueueService::new(db_pool.clone(), (*config).clone());
        let notification_service =
            CallNotificationService::new(db_pool.clone(), redis.clone(), config.clone());

        Self {
            db_pool,
            redis,
            config,
            session_service,
            queue_service,
            notification_service,
            call_service,
        }
    }

    /// Start sequential routing - main entry point
    pub async fn start_routing(
        &self,
        customer_id: Uuid,
        channel_id: String,
        keyword_id: Option<i32>,
        category_id: Option<i32>,
        questionnaire: &QuestionnaireData,
    ) -> Result<RoutingSession, AppError> {
        info!(
            "Starting sequential routing for customer {} on channel {}",
            customer_id, channel_id
        );

        // Create routing session
        let session = self
            .session_service
            .create_session(
                customer_id,
                channel_id.clone(),
                keyword_id,
                category_id,
                questionnaire,
            )
            .await?;

        // Build vendor queue
        let queue_entries = self
            .queue_service
            .build_vendor_queue(session.id, keyword_id, None) // TODO: Add customer location
            .await?;

        if queue_entries.is_empty() {
            warn!("No vendors found for routing session {}", session.id);
            self.session_service
                .finish_session(session.id, SessionStatus::Finished)
                .await?;
            return Err(AppError::NotFoundError(
                "No vendors available for this request".to_string(),
            ));
        }

        info!(
            "Created vendor queue with {} vendors for session {}",
            queue_entries.len(),
            session.id
        );

        Ok(session)
    }

    /// Ring the next vendor in the queue
    pub async fn ring_next_vendor(
        &self,
        routing_session_id: Uuid,
        channel_id: &str,
        user_map: UserConnMap,
    ) -> Result<bool, AppError> {
        info!(
            "Attempting to ring next vendor for session {}",
            routing_session_id
        );

        // Get session
        let session = self.session_service.get_session_by_id(routing_session_id).await?;

        // Check if session is already finished
        if session.is_finished() {
            info!("Session {} is already finished", routing_session_id);
            return Ok(false);
        }

        // Get next pending vendor
        let next_vendor = self.queue_service.get_next_vendor(routing_session_id).await?;

        let next_vendor = match next_vendor {
            Some(v) => v,
            None => {
                info!("No more vendors to ring for session {}", routing_session_id);
                // No more vendors - finish session
                self.session_service
                    .finish_session(routing_session_id, SessionStatus::Finished)
                    .await?;

                // Notify customer
                self.notify_no_vendors_available(&session, user_map).await;
                return Ok(false);
            }
        };

        info!(
            "Ringing vendor store {} (position {}) for session {}",
            next_vendor.store_id, next_vendor.position, routing_session_id
        );

        // Update session current vendor
        self.session_service
            .update_current_vendor(routing_session_id, next_vendor.store_id, next_vendor.position)
            .await?;

        // Mark vendor as ringing
        self.queue_service
            .mark_vendor_ringing(routing_session_id, next_vendor.store_id)
            .await?;

        // Get store name for notifications
        let store_name: Option<String> = sqlx::query_scalar(
            "SELECT name FROM stores WHERE id = $1"
        )
        .bind(next_vendor.store_id)
        .fetch_optional(&self.db_pool)
        .await
        .ok()
        .flatten();

        // Notify customer that vendor is ringing
        self.notify_vendor_ringing(&session, &next_vendor, store_name.as_deref(), user_map.clone()).await;

        // Get team members for this store to ring
        let resolver = RecipientResolverService::new(self.db_pool.clone(), self.config.clone());
        let store_id_str = next_vendor.store_id.to_string();
        
        // Convert intent_type to string
        let intent_type_str = match session.intent_type {
            crate::models::call::call::CallIntentType::BrowsingInquiry => "browsing_inquiry",
            crate::models::call::call::CallIntentType::ReadyToBuy => "ready_to_buy",
            crate::models::call::call::CallIntentType::Enquiry => "enquiry",
        };
        
        // Use same logic as store calls: ring owner + all active team members simultaneously
        let recipients = resolver
            .resolve_store_id(
                &store_id_str,
                Some(intent_type_str),
            )
            .await
            .map_err(|e| {
                error!("Failed to resolve store recipients: {}", e);
                AppError::DatabaseError(e.to_string())
            })?;

        info!(
            "Resolved {} team members for store {}: {:?}",
            recipients.callee_ids.len(),
            next_vendor.store_id,
            recipients.callee_ids
        );

        // Send notifications to all team members
        for callee_id in &recipients.callee_ids {
            let notification_data = CallNotificationData {
                callee_id: callee_id.clone(),
                caller_id: session.customer_id.to_string(),
                caller_name: None, // Will be fetched in notification service
                caller_full_name: None,
                caller_profile_image_url: None,
                call_type: "keyword_call".to_string(),
                channel_id: session.channel_id.clone().unwrap_or_default(),
                call_request: Some(session.request_description.clone()),
                store_id: Some(store_id_str.clone()),
                store_name: store_name.clone(),
                intent_type: Some(match session.intent_type {
                    crate::models::call::call::CallIntentType::BrowsingInquiry => "browsing_inquiry".to_string(),
                    crate::models::call::call::CallIntentType::ReadyToBuy => "ready_to_buy".to_string(),
                    crate::models::call::call::CallIntentType::Enquiry => "enquiry".to_string(),
                }),
                request_description: Some(session.request_description.clone()),
                questionnaire: Some(QuestionnaireData {
                    intent_type: match session.intent_type {
                        crate::models::call::call::CallIntentType::BrowsingInquiry => "browsing_inquiry".to_string(),
                        crate::models::call::call::CallIntentType::ReadyToBuy => "ready_to_buy".to_string(),
                        crate::models::call::call::CallIntentType::Enquiry => "enquiry".to_string(),
                    },
                    request_description: session.request_description.clone(),
                    urgency_level: match session.urgency_level {
                        crate::models::call::call::CallUrgencyLevel::VeryUrgent => "very_urgent".to_string(),
                        crate::models::call::call::CallUrgencyLevel::SomewhatUrgent => "somewhat_urgent".to_string(),
                        crate::models::call::call::CallUrgencyLevel::NotUrgent => "not_urgent".to_string(),
                    },
                    is_one_time: session.is_one_time,
                    location_type: session.location_type.map(|lt| match lt {
                        crate::models::call::call::CallLocationType::Home => "home".to_string(),
                        crate::models::call::call::CallLocationType::Office => "office".to_string(),
                        crate::models::call::call::CallLocationType::Other => "other".to_string(),
                    }),
                    frequency_type: match session.frequency_type {
                        crate::models::call::call::CallFrequencyType::Once => "once".to_string(),
                        crate::models::call::call::CallFrequencyType::Occasionally => "occasionally".to_string(),
                        crate::models::call::call::CallFrequencyType::VeryOften => "very_often".to_string(),
                    },
                    call_request_images: session.call_request_images.clone(),
                    confirmed: true,
                }),
                call_ui_type: Some("keyword".to_string()),
                call_uuid: None,
                token: None,
            };

            // Send push notification
            let notif_service = self.notification_service.clone();
            actix_rt::spawn(async move {
                notif_service
                    .send_firebase_call_notification(&notification_data)
                    .await;
            });

            // Send WebSocket if connected
            if let Some(sessions) = user_map.get(callee_id) {
                let channel_id_str = session.channel_id.as_ref().map(|s| s.as_str()).unwrap_or("");
                
                let ws_token = crate::utils::livekit::LiveKitTokenService::create_token(
                    &self.config.direct_call.livekit_api_key,
                    &self.config.direct_call.livekit_api_secret,
                    callee_id,
                    channel_id_str,
                    Some(3600),
                )
                .ok();

                let incoming_call = WsOutgoingMessage::IncomingCall {
                    caller_id: session.customer_id.to_string(),
                    caller_name: None,
                    caller_full_name: None,
                    caller_profile_image_url: None,
                    call_type: "keyword_call".to_string(),
                    channel_id: session.channel_id.clone().unwrap_or_default(),
                    status: "ringing".to_string(),
                    token: ws_token,
                    call_request: Some(session.request_description.clone()),
                    store_id: Some(store_id_str.clone()),
                    store_name: store_name.clone(),
                    intent_type: Some(match session.intent_type {
                        crate::models::call::call::CallIntentType::BrowsingInquiry => "browsing_inquiry".to_string(),
                        crate::models::call::call::CallIntentType::ReadyToBuy => "ready_to_buy".to_string(),
                        crate::models::call::call::CallIntentType::Enquiry => "enquiry".to_string(),
                    }),
                    request_description: Some(session.request_description.clone()),
                    urgency_level: Some(match session.urgency_level {
                        crate::models::call::call::CallUrgencyLevel::VeryUrgent => "very_urgent".to_string(),
                        crate::models::call::call::CallUrgencyLevel::SomewhatUrgent => "somewhat_urgent".to_string(),
                        crate::models::call::call::CallUrgencyLevel::NotUrgent => "not_urgent".to_string(),
                    }),
                    is_one_time: Some(session.is_one_time),
                    location_type: session.location_type.map(|lt| match lt {
                        crate::models::call::call::CallLocationType::Home => "home".to_string(),
                        crate::models::call::call::CallLocationType::Office => "office".to_string(),
                        crate::models::call::call::CallLocationType::Other => "other".to_string(),
                    }),
                    frequency_type: Some(match session.frequency_type {
                        crate::models::call::call::CallFrequencyType::Once => "once".to_string(),
                        crate::models::call::call::CallFrequencyType::Occasionally => "occasionally".to_string(),
                        crate::models::call::call::CallFrequencyType::VeryOften => "very_often".to_string(),
                    }),
                    call_request_images: session.call_request_images.clone(),
                };

                if let Ok(json) = serde_json::to_string(&incoming_call) {
                    for ws_session in sessions.iter() {
                        ws_session.do_send(SendText(json.clone()));
                    }
                }
            }
        }

        // Schedule timeout for this vendor
        self.schedule_vendor_timeout(routing_session_id, next_vendor.store_id, channel_id.to_string(), user_map);

        Ok(true)
    }

    /// Handle vendor acceptance
    pub async fn handle_vendor_accept(
        &self,
        routing_session_id: Uuid,
        store_id: Uuid,
        user_id: Uuid,
    ) -> Result<(), AppError> {
        info!(
            "Vendor {} accepted call for session {}",
            store_id, routing_session_id
        );

        // Update vendor status
        self.queue_service
            .update_vendor_status(routing_session_id, store_id, VendorStatus::Accepted)
            .await?;

        // Update session status to connected
        self.session_service
            .update_status(routing_session_id, SessionStatus::Connected)
            .await?;

        Ok(())
    }

    /// Handle vendor rejection
    pub async fn handle_vendor_reject(
        &self,
        routing_session_id: Uuid,
        store_id: Uuid,
    ) -> Result<(), AppError> {
        info!(
            "Vendor {} rejected call for session {}",
            store_id, routing_session_id
        );

        // Update vendor status
        self.queue_service
            .update_vendor_status(routing_session_id, store_id, VendorStatus::Rejected)
            .await?;

        Ok(())
    }

    /// Handle vendor reviewing (UI-only state)
    pub async fn handle_vendor_reviewing(
        &self,
        routing_session_id: Uuid,
        store_id: Uuid,
        user_id: Uuid,
        user_map: UserConnMap,
    ) -> Result<(), AppError> {
        info!(
            "Vendor {} user {} is reviewing call for session {}",
            store_id, user_id, routing_session_id
        );

        // Update vendor status to reviewing
        self.queue_service
            .update_vendor_status(routing_session_id, store_id, VendorStatus::Reviewing)
            .await?;

        // Update session status to reviewing
        self.session_service
            .update_status(routing_session_id, SessionStatus::Reviewing)
            .await?;

        // Get session
        let session = self.session_service.get_session_by_id(routing_session_id).await?;

        // Get reviewer name
        let reviewer_name: Option<String> = sqlx::query_scalar(
            "SELECT name FROM users WHERE id = $1"
        )
        .bind(user_id)
        .fetch_optional(&self.db_pool)
        .await
        .ok()
        .flatten();

        // Get store name
        let store_name: Option<String> = sqlx::query_scalar(
            "SELECT name FROM stores WHERE id = $1"
        )
        .bind(store_id)
        .fetch_optional(&self.db_pool)
        .await
        .ok()
        .flatten();

        // Notify customer
        if let Some(sessions) = user_map.get(&session.customer_id.to_string()) {
            let vendor_reviewing = WsOutgoingMessage::VendorReviewingSequential {
                channel_id: session.channel_id.clone().unwrap_or_default(),
                store_id: store_id.to_string(),
                store_name: store_name.unwrap_or_else(|| "Vendor".to_string()),
                reviewer_name: reviewer_name.clone().unwrap_or_else(|| "Someone".to_string()),
                message: format!(
                    "{} is reviewing your request...",
                    reviewer_name.unwrap_or_else(|| "The vendor".to_string())
                ),
            };

            if let Ok(json) = serde_json::to_string(&vendor_reviewing) {
                for session in sessions.iter() {
                    session.do_send(SendText(json.clone()));
                }
            }
        }

        Ok(())
    }

    /// Handle vendor timeout
    pub async fn handle_vendor_timeout(
        &self,
        routing_session_id: Uuid,
        store_id: Uuid,
        channel_id: String,
        user_map: UserConnMap,
    ) -> Result<(), AppError> {
        info!(
            "Vendor {} timed out for session {}",
            store_id, routing_session_id
        );

        // Check if vendor already accepted (race condition)
        if let Some(vendor) = self
            .queue_service
            .get_vendor_entry(routing_session_id, store_id)
            .await?
        {
            if vendor.get_status() == Ok(VendorStatus::Accepted) {
                info!("Vendor already accepted, ignoring timeout");
                return Ok(());
            }
        }

        // Update vendor status
        self.queue_service
            .update_vendor_status(routing_session_id, store_id, VendorStatus::Timeout)
            .await?;

        // Get session
        let session = self.session_service.get_session_by_id(routing_session_id).await?;

        // Notify customer about timeout
        if let Some(sessions) = user_map.get(&session.customer_id.to_string()) {
            let vendor_timeout = WsOutgoingMessage::VendorTimeout {
                channel_id: session.channel_id.clone().unwrap_or_default(),
                store_id: store_id.to_string(),
                message: "No response from vendor. Trying next vendor...".to_string(),
            };

            if let Ok(json) = serde_json::to_string(&vendor_timeout) {
                for ws_session in sessions.iter() {
                    ws_session.do_send(SendText(json.clone()));
                }
            }
        }

        // Ring next vendor
        self.ring_next_vendor(routing_session_id, &channel_id, user_map)
            .await?;

        Ok(())
    }

    /// Schedule timeout for a vendor (15 seconds)
    fn schedule_vendor_timeout(
        &self,
        routing_session_id: Uuid,
        store_id: Uuid,
        channel_id: String,
        user_map: UserConnMap,
    ) {
        let service = self.clone();
        actix_rt::spawn(async move {
            sleep(Duration::from_secs(SEQUENTIAL_TIMEOUT_SECONDS)).await;

            if let Err(e) = service
                .handle_vendor_timeout(routing_session_id, store_id, channel_id, user_map)
                .await
            {
                error!("Failed to handle vendor timeout: {}", e);
            }
        });
    }

    /// Notify customer that a vendor is ringing
    async fn notify_vendor_ringing(
        &self,
        session: &RoutingSession,
        vendor: &crate::models::call::routing_session::VendorQueueEntry,
        store_name: Option<&str>,
        user_map: UserConnMap,
    ) {
        if let Some(sessions) = user_map.get(&session.customer_id.to_string()) {
            // Increment revision
            let new_revision = self
                .session_service
                .increment_revision(session.id)
                .await
                .unwrap_or(session.revision);

            let vendor_ringing = WsOutgoingMessage::BatchCallCandidateUpdated {
                event_id: Uuid::new_v4(),
                batch_id: session.batch_id,
                channel_id: session.channel_id.clone().unwrap_or_default(),
                attempt_id: vendor.attempt_id,
                store_id: vendor.store_id.to_string(),
                position: vendor.position + 1, // 1-indexed for display
                status: "ringing".to_string(),
                reason: None,
                ring_started_at: vendor.ring_started_at,
                ring_expires_at: vendor.timeout_expires_at,
                revision: new_revision,
            };

            if let Ok(json) = serde_json::to_string(&vendor_ringing) {
                for session in sessions.iter() {
                    session.do_send(SendText(json.clone()));
                }
            }

            info!(
                "Notified caller: vendor {} ringing (attempt={:?}, revision={})",
                vendor.store_id, vendor.attempt_id, new_revision
            );
        }
    }

    /// Notify customer that no vendors are available
    async fn notify_no_vendors_available(&self, session: &RoutingSession, user_map: UserConnMap) {
        // Calculate deterministic terminal reason
        let terminal_reason = self
            .queue_service
            .calculate_terminal_reason(session.id)
            .await
            .unwrap_or_else(|_| "mixed".to_string());

        // Save terminal reason to session
        let _ = self
            .session_service
            .set_terminal_reason(session.id, &terminal_reason)
            .await;

        let tried_count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM vendor_queue WHERE routing_session_id = $1"
        )
        .bind(session.id)
        .fetch_one(&self.db_pool)
        .await
        .unwrap_or(0);

        if let Some(sessions) = user_map.get(&session.customer_id.to_string()) {
            let message = match terminal_reason.as_str() {
                "all_declined" => "All vendors declined your request.",
                "all_timed_out" => "No vendors responded in time.",
                "no_vendors_available" => "No vendors are currently available.",
                _ => "Unable to connect to any vendor at this time.",
            };

            let no_vendors = WsOutgoingMessage::CallDispatchFailed {
                event_id: Uuid::new_v4(),
                batch_id: session.batch_id,
                channel_id: session.channel_id.clone().unwrap_or_default(),
                terminal_reason: terminal_reason.clone(),
                message: message.to_string(),
                tried_count: tried_count as i32,
                revision: session.revision,
            };

            if let Ok(json) = serde_json::to_string(&no_vendors) {
                for session in sessions.iter() {
                    session.do_send(SendText(json.clone()));
                }
            }
        }

        info!(
            "Batch exhausted: session={}, reason={}, tried={}",
            session.id, terminal_reason, tried_count
        );
    }
}

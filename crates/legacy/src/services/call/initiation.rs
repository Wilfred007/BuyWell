use crate::config::Config;
use crate::db::DbPool;
use crate::models::call::call::CallIntentType;
use crate::models::call::{CallSetupContext, ParticipantContext, ResolvedRecipients};
use crate::services::call::notification::CallNotificationService;
use crate::services::call::profile::CallProfileService;
use crate::services::call::recipient_resolver::RecipientResolverService;
use crate::services::call_queue_service::CallQueueService;
use crate::services::call_service::CallService;
use crate::services::call_settings_service::CallSettingsService;
use crate::validation::call::{validate_has_callees, validate_store_call_params, ValidationError};
use log::{error, info};
use redis::Client as RedisClient;
use std::sync::Arc;
use uuid::Uuid;

/// Service for initiating calls with validation and setup
pub struct CallInitiationService {
    db_pool: DbPool,
    redis: Arc<RedisClient>,
    config: Arc<Config>,
    call_service: Arc<CallService>,
    profile_service: CallProfileService,
    resolver_service: RecipientResolverService,
    notification_service: CallNotificationService,
}

impl CallInitiationService {
    pub fn new(
        db_pool: DbPool,
        redis: Arc<RedisClient>,
        config: Arc<Config>,
        call_service: Arc<CallService>,
    ) -> Self {
        let profile_service = CallProfileService::new(db_pool.clone(), config.clone());
        let resolver_service = RecipientResolverService::new(db_pool.clone(), config.clone());
        let notification_service =
            CallNotificationService::new(db_pool.clone(), redis.clone(), config.clone());

        Self {
            db_pool,
            redis,
            config,
            call_service,
            profile_service,
            resolver_service,
            notification_service,
        }
    }

    /// Validate call setup parameters
    pub fn validate_call_params(&self, context: &CallSetupContext) -> Result<(), ValidationError> {
        // Validate we have at least one callee target
        validate_has_callees(
            &context.initial_callees,
            context.product_id,
            context.store_id.as_ref(),
        )?;

        // Validate questionnaire for store/keyword calls
        validate_store_call_params(
            &context.initial_callees,
            context.product_id,
            context.store_id.as_ref(),
            &context.questionnaire,
        )?;

        Ok(())
    }

    /// Resolve all recipients (product/store IDs to user IDs)
    pub async fn resolve_recipients(
        &self,
        context: &CallSetupContext,
    ) -> Result<ResolvedRecipients, Box<dyn std::error::Error + Send + Sync>> {
        let intent_type = context
            .questionnaire
            .as_ref()
            .map(|q| q.intent_type.as_str());

        self.resolver_service
            .resolve_all_recipients(
                context.initial_callees.clone(),
                context.product_id,
                context.store_id.as_deref(),
                intent_type,
            )
            .await
    }

    /// Check if call should be queued (all recipients busy)
    pub async fn check_and_enqueue_if_needed(
        &self,
        recipients: &ResolvedRecipients,
        context: &CallSetupContext,
    ) -> Result<Option<String>, Box<dyn std::error::Error + Send + Sync>> {
        // Only check queue for store-based calls
        if recipients.store_callee_map.is_empty() {
            return Ok(None);
        }

        // Get store_id from the first entry
        let store_id_str = match recipients.store_callee_map.values().next() {
            Some(sid) => sid,
            None => return Ok(None),
        };

        let store_id_uuid = Uuid::parse_str(store_id_str)?;

        let queue_service = CallQueueService::new(self.db_pool.clone(), (*self.config).clone());

        // Check if all recipients are busy
        let all_busy = queue_service
            .are_all_recipients_busy(&recipients.callee_ids)
            .await?;

        if !all_busy {
            return Ok(None);
        }

        info!(
            "All recipients busy for store_id: {}, recipient_ids: {:?}, checking call waiting",
            store_id_str, recipients.callee_ids
        );

        // Log which recipients are busy for debugging
        for recipient_id in &recipients.callee_ids {
            let is_busy = queue_service
                .is_user_busy(recipient_id)
                .await
                .unwrap_or(false);
            if is_busy {
                // Check what calls are making them busy
                let busy_calls: Vec<(String, String, String)> = sqlx::query_as(
                    r#"
                    SELECT channel_id, caller_id, callee_id, status
                    FROM calls 
                    WHERE (caller_id = $1 OR callee_id = $1) 
                    AND status IN ('ringing', 'accepted')
                    LIMIT 5
                    "#,
                )
                .bind(recipient_id)
                .fetch_all(&self.db_pool)
                .await
                .unwrap_or_default();

                info!(
                    "Recipient {} is busy due to {} active call(s): {:?}",
                    recipient_id,
                    busy_calls.len(),
                    busy_calls
                );
            }
        }

        // Get store owner's call settings
        let store_owner_id =
            crate::utils::ws::get_store_owner_id_from_uuid(&self.db_pool, store_id_uuid).await?;

        let settings_service =
            CallSettingsService::new(self.db_pool.clone(), (*self.config).clone());

        let settings = settings_service
            .get_call_settings(store_owner_id)
            .await?
            .ok_or_else(|| {
                format!(
                    "Store owner call settings not found for store_id: {}, owner_id: {}",
                    store_id_uuid, store_owner_id
                )
            })?;

        info!(
            "Store owner {} call settings: call_waiting_enabled={}, queue_enabled={}, availability_mode={:?}",
            store_owner_id, settings.call_waiting_enabled, settings.queue_enabled, settings.availability_mode
        );

        if !settings.call_waiting_enabled {
            return Err(format!(
                "The store is currently busy and not accepting calls in queue. Call waiting is disabled for store owner {}.",
                store_owner_id
            ).into());
        }

        // Check queue size
        let current_queue_size = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM call_queue WHERE store_id = $1 AND status = 'queued'",
        )
        .bind(store_id_uuid)
        .fetch_one(&self.db_pool)
        .await?;

        if current_queue_size >= settings.max_queue_size as i64 {
            return Err("Call queue is full. Please try again later.".into());
        }

        // Add to queue - only intent_type and request_description are required
        let questionnaire = match context.questionnaire.as_ref() {
            Some(q) => q,
            None => {
                return Err("Store call requires intent_type and request_description to be queued.".into());
            }
        };

        let intent_type_enum = parse_intent_type(&questionnaire.intent_type);
        let urgency_level_enum = parse_urgency_level(&questionnaire.urgency_level);
        let location_type_enum = questionnaire.location_type.as_deref().and_then(parse_location_type);
        let frequency_type_enum = parse_frequency_type(&questionnaire.frequency_type);

        let queue_entry = queue_service
            .add_to_queue(
                store_id_uuid,
                &context.caller_id,
                intent_type_enum,
                Some(&questionnaire.request_description),
                urgency_level_enum,
                Some(questionnaire.is_one_time),
                location_type_enum,
                frequency_type_enum,
                settings.queue_timeout_seconds,
            )
            .await?;

        info!(
            "Call added to queue: queue_id={}, store_id={}, caller_id={}, position={}",
            queue_entry.id, store_id_str, context.caller_id, queue_entry.queue_position
        );

        Ok(Some(queue_entry.id.to_string()))
    }

    /// Insert call records in database for all callees
    pub async fn create_call_records(
        &self,
        context: &CallSetupContext,
        recipients: &ResolvedRecipients,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        for callee_id in &recipients.callee_ids {
            let store_id = recipients.get_store_id(callee_id);

            // Extract questionnaire data if present
            let (intent_type, request_desc, urgency, is_one_time, location, frequency, confirmed) =
                if let Some(ref q) = context.questionnaire {
                    (
                        Some(q.intent_type.as_str()),
                        Some(q.request_description.as_str()),
                        Some(q.urgency_level.as_str()),
                        Some(q.is_one_time),
                        q.location_type.as_deref(),
                        Some(q.frequency_type.as_str()),
                        q.confirmed,
                    )
                } else {
                    (None, None, None, None, None, None, false)
                };

            self.call_service
                .insert_call(
                    &context.caller_id,
                    callee_id,
                    &context.call_type,
                    &context.channel_id,
                    "", // No token during ringing phase
                    store_id.map(|s| s.as_str()),
                    intent_type,
                    request_desc,
                    urgency,
                    is_one_time,
                    location,
                    frequency,
                    confirmed,
                )
                .await?;
        }

        // Update status to "ringing"
        self.call_service
            .update_call_status(&context.channel_id, "ringing")
            .await?;

        Ok(())
    }

    /// Fetch profiles for all participants
    pub async fn fetch_participant_profiles(
        &self,
        context: &CallSetupContext,
        recipients: &ResolvedRecipients,
    ) -> Result<ParticipantContext, Box<dyn std::error::Error + Send + Sync>> {
        let mut participant_ctx =
            ParticipantContext::new(context.caller_id.clone(), recipients.callee_ids.clone());

        // Fetch caller profile
        match self
            .profile_service
            .fetch_user_profile(&context.caller_id)
            .await
        {
            Ok(profile) => participant_ctx.caller_profile = Some(profile),
            Err(e) => {
                error!(
                    "Failed to fetch caller profile for {}: {}",
                    context.caller_id, e
                );
            }
        }

        // Fetch callee profiles
        let mut profiles_to_fetch = Vec::new();
        for callee_id in &recipients.callee_ids {
            let store_id = recipients.get_store_id(callee_id).map(|s| s.clone());
            profiles_to_fetch.push((callee_id.clone(), store_id));
        }

        participant_ctx.callee_profiles = self
            .profile_service
            .fetch_multiple_profiles(&profiles_to_fetch)
            .await;

        info!(
            "Fetched profiles for {} callee(s)",
            participant_ctx.callee_profiles.len()
        );

        Ok(participant_ctx)
    }
}

// Helper functions to parse enum types
fn parse_intent_type(intent: &str) -> Option<CallIntentType> {
    match intent {
        "browsing_inquiry" => Some(CallIntentType::BrowsingInquiry),
        "ready_to_buy" => Some(CallIntentType::ReadyToBuy),
        "enquiry" => Some(CallIntentType::Enquiry),
        _ => None,
    }
}

fn parse_urgency_level(urgency: &str) -> Option<crate::models::call::call::CallUrgencyLevel> {
    match urgency {
        "very_urgent" => Some(crate::models::call::call::CallUrgencyLevel::VeryUrgent),
        "somewhat_urgent" => Some(crate::models::call::call::CallUrgencyLevel::SomewhatUrgent),
        "not_urgent" => Some(crate::models::call::call::CallUrgencyLevel::NotUrgent),
        _ => None,
    }
}

fn parse_location_type(location: &str) -> Option<crate::models::call::call::CallLocationType> {
    match location {
        "home" => Some(crate::models::call::call::CallLocationType::Home),
        "office" => Some(crate::models::call::call::CallLocationType::Office),
        "other" => Some(crate::models::call::call::CallLocationType::Other),
        _ => None,
    }
}

fn parse_frequency_type(frequency: &str) -> Option<crate::models::call::call::CallFrequencyType> {
    match frequency {
        "once" => Some(crate::models::call::call::CallFrequencyType::Once),
        "occasionally" => Some(crate::models::call::call::CallFrequencyType::Occasionally),
        "very_often" => Some(crate::models::call::call::CallFrequencyType::VeryOften),
        _ => None,
    }
}

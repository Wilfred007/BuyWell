use crate::config::Config;
use crate::db::DbPool;
use crate::models::call::{CallAcceptanceResult, ParticipantProfile};
use crate::services::call::profile::CallProfileService;
use crate::services::call_service::CallService;
use crate::utils::livekit::LiveKitTokenService;
use log::{error, info, warn};
use std::collections::HashMap;
use std::env;
use std::sync::Arc;

/// Service for handling call acceptance and LiveKit token generation
pub struct CallAcceptanceService {
    db_pool: DbPool,
    config: Arc<Config>,
    call_service: Arc<CallService>,
    profile_service: CallProfileService,
}

impl CallAcceptanceService {
    pub fn new(db_pool: DbPool, config: Arc<Config>, call_service: Arc<CallService>) -> Self {
        let profile_service = CallProfileService::new(db_pool.clone(), config.clone());

        Self {
            db_pool,
            config,
            call_service,
            profile_service,
        }
    }

    /// Accept a call and generate LiveKit tokens for all participants
    pub async fn accept_call(
        &self,
        channel_id: &str,
        accepting_user_id: &str,
    ) -> Result<CallAcceptanceResult, Box<dyn std::error::Error + Send + Sync>> {
        // Update call status to "accepted" (atomic - only first accept wins)
        match self
            .call_service
            .update_call_status(channel_id, "accepted")
            .await
        {
            Ok(_) => {
                info!(
                    "Call accepted by user {} for channel {}",
                    accepting_user_id, channel_id
                );
            }
            Err(e) => {
                // Check if error is because call was already accepted
                if e.to_string().contains("already been accepted") {
                    return Err("This call has already been answered by someone else".into());
                } else {
                    return Err(e.into());
                }
            }
        }

        // Fetch all calls with this channel_id — when a store call fanned out
        // to multiple team members, there's one row per resolved callee.
        let calls = self.fetch_channel_calls(channel_id).await?;

        if calls.is_empty() {
            return Err("No calls found for channel_id".into());
        }

        let caller_id = calls[0].caller_id.clone();

        // Only the caller and the accepting callee are connected to the call.
        // Everyone else who was ringing (other fanned-out team members) is a
        // "loser" of the accept race and must be dismissed, not joined.
        let mut connected: std::collections::HashSet<String> = std::collections::HashSet::new();
        connected.insert(caller_id.clone());
        connected.insert(accepting_user_id.to_string());
        let participants: Vec<String> = connected.into_iter().collect();

        let losing_callee_ids: Vec<String> = calls
            .iter()
            .map(|c| c.callee_id.clone())
            .filter(|callee_id| callee_id != accepting_user_id)
            .collect();

        info!(
            "Call accepted by {} - connecting participants: {:?}, dismissing {} other ringing recipient(s)",
            accepting_user_id, participants, losing_callee_ids.len()
        );

        // Fetch profile information only for the two connected participants.
        let connected_calls: Vec<crate::models::call::call::Call> = calls
            .iter()
            .filter(|c| c.callee_id == accepting_user_id)
            .cloned()
            .collect();
        let participant_profiles = self.fetch_all_participant_profiles(&connected_calls).await;

        info!(
            "Fetched profiles for {} participant(s)",
            participant_profiles.len()
        );

        // Generate LiveKit tokens only for the connected participants.
        let tokens = self.generate_tokens_for_participants(&participants, channel_id)?;

        Ok(CallAcceptanceResult {
            channel_id: channel_id.to_string(),
            participants,
            participant_profiles,
            tokens,
            losing_callee_ids,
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

    /// Fetch profiles for all participants in the call
    async fn fetch_all_participant_profiles(
        &self,
        calls: &[crate::models::call::call::Call],
    ) -> Vec<ParticipantProfile> {
        let mut participant_profiles: Vec<ParticipantProfile> = Vec::new();

        // Get unique participant IDs
        let mut participant_ids: std::collections::HashSet<String> =
            std::collections::HashSet::new();
        participant_ids.insert(calls[0].caller_id.clone());

        for call in calls {
            participant_ids.insert(call.callee_id.clone());
        }

        for participant_id in participant_ids {
            // Check if this participant is a callee (not caller)
            let is_callee = calls.iter().any(|c| c.callee_id == participant_id);

            // If callee, check if they were called via a store/product
            if is_callee {
                // Find the call record for this callee to get the store_id
                let call_record = calls.iter().find(|c| c.callee_id == participant_id);

                // Check if this call has a store_id (was called via store/product)
                if let Some(call) = call_record {
                    if let Some(ref stored_store_id) = call.store_id {
                        // Try to fetch store profile
                        match self
                            .profile_service
                            .fetch_store_profile(stored_store_id, &participant_id)
                            .await
                        {
                            Ok(profile) => {
                                participant_profiles.push(profile);
                                continue;
                            }
                            Err(e) => {
                                warn!(
                                    "Failed to fetch store profile for store {} (user {}): {}",
                                    stored_store_id, participant_id, e
                                );
                                // Fall through to user profile
                            }
                        }
                    }
                }
            }

            // Fetch user profile (for caller or callee who wasn't called via store)
            let store_id_for_participant = if is_callee {
                calls
                    .iter()
                    .find(|c| c.callee_id == participant_id)
                    .and_then(|c| c.store_id.as_ref())
                    .map(|sid| sid.to_string())
            } else {
                None
            };

            let profile = self
                .profile_service
                .fetch_participant_profile(&participant_id, store_id_for_participant.as_deref())
                .await;

            participant_profiles.push(profile);
        }

        participant_profiles
    }

    /// Generate LiveKit tokens for all participants
    fn generate_tokens_for_participants(
        &self,
        participants: &[String],
        channel_id: &str,
    ) -> Result<HashMap<String, String>, Box<dyn std::error::Error + Send + Sync>> {
        let api_key = env::var("LIVEKIT_API_KEY").unwrap_or_else(|_| "devkey".to_string());
        let api_secret = env::var("LIVEKIT_API_SECRET").unwrap_or_else(|_| "devsecret".to_string());
        let ttl_secs: Option<u64> = env::var("LIVEKIT_ROOM_TTL_SECS")
            .ok()
            .and_then(|v| v.parse().ok());

        let mut tokens = HashMap::new();

        for participant_id in participants {
            match LiveKitTokenService::create_token(
                &api_key,
                &api_secret,
                participant_id,
                channel_id,
                ttl_secs,
            ) {
                Ok(token) => {
                    tokens.insert(participant_id.clone(), token);
                }
                Err(e) => {
                    error!(
                        "Failed to generate LiveKit token for participant {}: {}",
                        participant_id, e
                    );
                    return Err(format!("Failed to generate token for {}", participant_id).into());
                }
            }
        }

        Ok(tokens)
    }
}

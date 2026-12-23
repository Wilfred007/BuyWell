use serde::Serialize;
use std::collections::HashMap;

/// Context for initiating a call with all required parameters
#[derive(Debug, Clone)]
pub struct CallSetupContext {
    pub caller_id: String,
    pub initial_callees: Vec<String>,
    pub product_id: Option<i32>,
    pub store_id: Option<String>,
    pub call_type: String,
    pub call_request: Option<String>,
    pub channel_id: String,
    pub questionnaire: Option<QuestionnaireData>,
}

/// Questionnaire data for store/keyword calls
#[derive(Debug, Clone)]
pub struct QuestionnaireData {
    pub intent_type: String,
    pub request_description: String,
    pub urgency_level: String,
    pub is_one_time: bool,
    pub location_type: Option<String>,
    pub frequency_type: String,
    pub call_request_images: Option<Vec<String>>,
    pub confirmed: bool,
}

/// Resolved recipient information after product/store resolution
#[derive(Debug, Clone)]
pub struct ResolvedRecipients {
    pub callee_ids: Vec<String>,
    /// Maps callee_id -> store_id for store-based calls
    pub store_callee_map: HashMap<String, String>,
}

impl ResolvedRecipients {
    pub fn new() -> Self {
        Self {
            callee_ids: Vec::new(),
            store_callee_map: HashMap::new(),
        }
    }

    pub fn add_callee(&mut self, callee_id: String) {
        self.callee_ids.push(callee_id);
    }

    pub fn add_store_callee(&mut self, callee_id: String, store_id: String) {
        self.callee_ids.push(callee_id.clone());
        self.store_callee_map.insert(callee_id, store_id);
    }

    pub fn is_store_based(&self, callee_id: &str) -> bool {
        self.store_callee_map.contains_key(callee_id)
    }

    pub fn get_store_id(&self, callee_id: &str) -> Option<&String> {
        self.store_callee_map.get(callee_id)
    }

    pub fn is_empty(&self) -> bool {
        self.callee_ids.is_empty()
    }
}

/// Profile information for a call participant
#[derive(Debug, Serialize, Clone)]
pub struct ParticipantProfile {
    pub user_id: String,
    pub name: Option<String>,
    pub full_name: Option<String>,
    pub profile_image_url: Option<String>,
    pub store_id: Option<String>,
}

/// Complete participant context with IDs and profiles
#[derive(Debug, Clone)]
pub struct ParticipantContext {
    pub caller_id: String,
    pub callee_ids: Vec<String>,
    pub caller_profile: Option<ParticipantProfile>,
    pub callee_profiles: Vec<ParticipantProfile>,
}

impl ParticipantContext {
    pub fn new(caller_id: String, callee_ids: Vec<String>) -> Self {
        Self {
            caller_id,
            callee_ids,
            caller_profile: None,
            callee_profiles: Vec::new(),
        }
    }

    pub fn all_participant_ids(&self) -> Vec<String> {
        let mut ids = vec![self.caller_id.clone()];
        ids.extend(self.callee_ids.clone());
        ids
    }
}

/// Data required for sending call notifications
#[derive(Debug, Clone)]
pub struct CallNotificationData {
    pub callee_id: String,
    pub caller_id: String,
    pub caller_name: Option<String>,
    pub caller_full_name: Option<String>,
    pub caller_profile_image_url: Option<String>,
    pub call_type: String,
    pub channel_id: String,
    pub call_request: Option<String>,
    pub store_id: Option<String>,
    pub store_name: Option<String>, // Store name, shown on team members' incoming-call screen
    pub questionnaire: Option<QuestionnaireData>,
    pub call_ui_type: Option<String>, // "store" for store calls, defaults to "store"
    pub call_uuid: Option<String>,    // UUID from calls table for CallKit/ConnectionService
    pub token: Option<String>,        // LiveKit token for joining the call directly
    // Top-level intent/description — available for all call types, not just store calls
    pub intent_type: Option<String>,
    pub request_description: Option<String>,
}

/// Result of call acceptance processing
#[derive(Debug)]
pub struct CallAcceptanceResult {
    pub channel_id: String,
    pub participants: Vec<String>,
    pub participant_profiles: Vec<ParticipantProfile>,
    pub tokens: HashMap<String, String>, // participant_id -> livekit_token
    /// Other callees who were also ringing for this channel (e.g. fanned-out
    /// store team members) but did not accept — these should be sent a
    /// dismiss signal ("answered_elsewhere"), not a join token.
    pub losing_callee_ids: Vec<String>,
}

/// Context for call termination
#[derive(Debug, Clone)]
pub struct CallTerminationContext {
    pub channel_id: String,
    pub ended_by: String,
    pub participants: Vec<String>,
}

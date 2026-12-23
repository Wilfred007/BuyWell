use crate::models::call::call::CallIntentType;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

/// Call routing settings model for database operations
#[derive(Debug, Serialize, Deserialize, FromRow, Clone)]
pub struct CallRoutingSetting {
    pub id: Uuid,
    pub store_id: Uuid,
    pub intent_type: CallIntentType,
    pub team_member_id: Uuid,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Routing rule for a specific intent type
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct RoutingRule {
    pub owner: bool, // Whether owner is included in routing (default: true)
    pub team_member_ids: Vec<Uuid>, // List of team member IDs
}

/// DTO for call routing settings response
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct CallRoutingSettingsDto {
    pub store_id: Uuid,
    pub owner_id: Uuid, // Store owner ID - always included
    pub routing_rules: std::collections::HashMap<String, RoutingRule>, // intent_type -> RoutingRule
}

/// Request to update call routing settings (full replace)
#[derive(Debug, Deserialize)]
pub struct UpdateCallRoutingSettingsRequest {
    pub store_id: Uuid,
    pub routing_rules: std::collections::HashMap<String, RoutingRule>, // intent_type -> RoutingRule
}

/// Request to add a single routing rule
#[derive(Debug, Deserialize)]
pub struct AddCallRoutingRuleRequest {
    pub store_id: Uuid,
    pub intent_type: String, // "browsing_inquiry", "ready_to_buy", or "enquiry"
    pub team_member_id: Uuid,
}

/// Request to delete routing rules
#[derive(Debug, Deserialize)]
pub struct DeleteCallRoutingRuleRequest {
    pub store_id: Uuid,
    pub intent_type: Option<String>, // Optional - if not provided, deletes all for store
    pub team_member_id: Option<Uuid>, // Optional - if not provided, deletes all for intent_type
}

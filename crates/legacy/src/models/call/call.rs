use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

/// Call intent type enum
#[derive(Debug, Serialize, Deserialize, sqlx::Type, PartialEq, Eq, Copy, Clone)]
#[sqlx(type_name = "call_intent_type", rename_all = "snake_case")]
pub enum CallIntentType {
    BrowsingInquiry,
    ReadyToBuy,
    Enquiry,
}

/// Call urgency level enum
#[derive(Debug, Serialize, Deserialize, sqlx::Type, PartialEq, Eq, Copy, Clone)]
#[sqlx(type_name = "call_urgency_level", rename_all = "snake_case")]
pub enum CallUrgencyLevel {
    VeryUrgent,
    SomewhatUrgent,
    NotUrgent,
}

/// Call location type enum
#[derive(Debug, Serialize, Deserialize, sqlx::Type, PartialEq, Eq, Copy, Clone)]
#[sqlx(type_name = "call_location_type", rename_all = "snake_case")]
pub enum CallLocationType {
    Home,
    Office,
    Other,
}

/// Call frequency type enum
#[derive(Debug, Serialize, Deserialize, sqlx::Type, PartialEq, Eq, Copy, Clone)]
#[sqlx(type_name = "call_frequency_type", rename_all = "snake_case")]
pub enum CallFrequencyType {
    Once,
    Occasionally,
    VeryOften,
}

#[derive(Debug, Serialize, Deserialize, FromRow, Clone)]
pub struct Call {
    pub id: Uuid,
    pub caller_id: String,
    pub callee_id: String,
    pub call_type: String,
    pub channel_id: String,
    pub token: String,
    pub status: String,           // pending, accepted, declined, ended
    pub store_id: Option<String>, // The store_id that was used to initiate this call (null for direct calls)
    pub intent_type: Option<CallIntentType>,
    pub request_description: Option<String>,
    pub urgency_level: Option<CallUrgencyLevel>,
    pub is_one_time: Option<bool>,
    pub location_type: Option<CallLocationType>,
    pub frequency_type: Option<CallFrequencyType>,
    pub questionnaire_confirmed: bool,
    pub created_at: DateTime<Utc>,
}

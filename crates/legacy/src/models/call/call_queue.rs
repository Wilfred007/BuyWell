use crate::models::call::call::{
    CallFrequencyType, CallIntentType, CallLocationType, CallUrgencyLevel,
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

/// Call queue model for database operations
#[derive(Debug, Serialize, Deserialize, FromRow, Clone)]
pub struct CallQueue {
    pub id: Uuid,
    pub store_id: Uuid,
    pub caller_id: String,
    pub callee_id: Option<String>,
    pub intent_type: Option<CallIntentType>,
    pub request_description: Option<String>,
    pub urgency_level: Option<CallUrgencyLevel>,
    pub is_one_time: Option<bool>,
    pub location_type: Option<CallLocationType>,
    pub frequency_type: Option<CallFrequencyType>,
    pub queue_position: i32,
    pub channel_id: Option<String>,
    pub status: String, // queued, connecting, expired, cancelled, connected
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub connected_at: Option<DateTime<Utc>>,
    pub updated_at: DateTime<Utc>,
}

/// DTO for call queue entry
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct CallQueueDto {
    pub id: Uuid,
    pub store_id: Uuid,
    pub caller_id: String,
    pub callee_id: Option<String>,
    pub intent_type: Option<String>,
    pub request_description: Option<String>,
    pub urgency_level: Option<String>,
    pub is_one_time: Option<bool>,
    pub location_type: Option<String>,
    pub frequency_type: Option<String>,
    pub queue_position: i32,
    pub channel_id: Option<String>,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    pub connected_at: Option<DateTime<Utc>>,
}

/// Request to cancel a queued call
#[derive(Debug, Deserialize)]
pub struct CancelQueuedCallRequest {
    pub queue_id: Uuid,
}

/// Response for queue position update
#[derive(Debug, Serialize, Clone)]
pub struct QueuePositionResponse {
    pub position: i32,
    pub total_in_queue: i32,
    pub estimated_wait_time: Option<i32>, // seconds
}

impl From<CallQueue> for CallQueueDto {
    fn from(queue: CallQueue) -> Self {
        Self {
            id: queue.id,
            store_id: queue.store_id,
            caller_id: queue.caller_id,
            callee_id: queue.callee_id,
            intent_type: queue.intent_type.map(|i| match i {
                CallIntentType::BrowsingInquiry => "browsing_inquiry".to_string(),
                CallIntentType::ReadyToBuy => "ready_to_buy".to_string(),
                CallIntentType::Enquiry => "enquiry".to_string(),
            }),
            request_description: queue.request_description,
            urgency_level: queue.urgency_level.map(|u| match u {
                CallUrgencyLevel::VeryUrgent => "very_urgent".to_string(),
                CallUrgencyLevel::SomewhatUrgent => "somewhat_urgent".to_string(),
                CallUrgencyLevel::NotUrgent => "not_urgent".to_string(),
            }),
            is_one_time: queue.is_one_time,
            location_type: queue.location_type.map(|l| match l {
                CallLocationType::Home => "home".to_string(),
                CallLocationType::Office => "office".to_string(),
                CallLocationType::Other => "other".to_string(),
            }),
            frequency_type: queue.frequency_type.map(|f| match f {
                CallFrequencyType::Once => "once".to_string(),
                CallFrequencyType::Occasionally => "occasionally".to_string(),
                CallFrequencyType::VeryOften => "very_often".to_string(),
            }),
            queue_position: queue.queue_position,
            channel_id: queue.channel_id,
            status: queue.status,
            created_at: queue.created_at,
            expires_at: queue.expires_at,
            connected_at: queue.connected_at,
        }
    }
}

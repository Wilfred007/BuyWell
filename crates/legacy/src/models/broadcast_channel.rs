use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Request to create a broadcast channel
#[derive(Debug, Deserialize)]
pub struct CreateBroadcastChannelRequest {
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub image_url: Option<String>,
    #[serde(default)]
    pub store_id: Option<Uuid>,
    pub member_ids: Vec<Uuid>,
}

/// Request to add members to a channel
#[derive(Debug, Deserialize)]
pub struct AddMembersRequest {
    pub member_ids: Vec<Uuid>,
}

/// Request to record a broadcast message
#[derive(Debug, Deserialize)]
pub struct RecordBroadcastRequest {
    pub text: String,
    pub deliveries: Vec<BroadcastDeliveryRequest>,
}

#[derive(Debug, Deserialize)]
pub struct BroadcastDeliveryRequest {
    pub member_user_id: Uuid,
    pub dm_message_id: Uuid,
}

/// Member info DTO
#[derive(Debug, Serialize, Deserialize)]
pub struct BroadcastMemberDto {
    pub user_id: String,
    pub name: String,
    pub profile_image_url: Option<String>,
}

/// Delivery info for a broadcast message
#[derive(Debug, Serialize)]
pub struct BroadcastDeliveryDto {
    pub member_user_id: String,
    pub name: String,
    pub dm_message_id: String,
    pub read_at: Option<DateTime<Utc>>,
}

/// Broadcast message DTO (one broadcast sent to the channel)
#[derive(Debug, Serialize)]
pub struct BroadcastMessageDto {
    pub id: String,
    pub text: String,
    pub created_at: DateTime<Utc>,
    pub read_by_all: bool,
    pub delivery: Vec<BroadcastDeliveryDto>,
}

/// Full broadcast channel DTO
#[derive(Debug, Serialize)]
pub struct BroadcastChannelDto {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub image_url: Option<String>,
    pub store_id: Option<String>,
    pub store_name: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub members: Vec<BroadcastMemberDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub messages: Option<Vec<BroadcastMessageDto>>,
}

/// List item (without full message history)
#[derive(Debug, Serialize)]
pub struct BroadcastChannelListItemDto {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub image_url: Option<String>,
    pub store_id: Option<String>,
    pub store_name: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub member_count: i64,
}

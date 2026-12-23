use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

/// Request to create a group conversation
#[derive(Debug, Deserialize)]
pub struct CreateGroupRequest {
    pub name: String,                // 1-60 chars
    pub description: Option<String>, // 0-100 chars
    pub image_url: Option<String>,
    pub store_id: Option<Uuid>,      // Optional store context
    pub member_ids: Vec<Uuid>,       // Initial members (excluding creator)
}

/// Participant in a conversation
#[derive(Debug, Serialize, Deserialize, FromRow, Clone)]
pub struct ConversationParticipant {
    pub id: Uuid,
    pub conversation_id: Uuid,
    pub user_id: Uuid,
    pub role: String, // 'owner' | 'member'
    pub joined_at: DateTime<Utc>,
    pub left_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Participant info for API responses
#[derive(Debug, Serialize, Clone)]
pub struct ParticipantInfo {
    pub user_id: String,
    pub name: String,
    pub profile_image_url: Option<String>,
    pub role: String, // 'owner' | 'member'
}

/// Message read receipt
#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct MessageRead {
    pub message_id: Uuid,
    pub user_id: Uuid,
    pub read_at: DateTime<Utc>,
}

/// Group conversation DTO (for API responses)
#[derive(Debug, Serialize)]
pub struct GroupConversationDto {
    pub id: String,
    pub conversation_type: String, // 'group'
    pub name: String,
    pub description: Option<String>,
    pub image_url: Option<String>,
    pub store_id: Option<String>,
    pub participants: Vec<ParticipantInfo>,
    pub last_message_at: Option<DateTime<Utc>>,
    pub unread_count: i64,
    pub created_at: DateTime<Utc>,
}

/// Conversation type enum
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ConversationType {
    UserToUser,
    UserToVendor,
    Group,
}

impl ConversationType {
    pub fn as_str(&self) -> &str {
        match self {
            ConversationType::UserToUser => "user_to_user",
            ConversationType::UserToVendor => "user_to_vendor",
            ConversationType::Group => "group",
        }
    }

    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "user_to_user" => Some(ConversationType::UserToUser),
            "user_to_vendor" => Some(ConversationType::UserToVendor),
            "group" => Some(ConversationType::Group),
            _ => None,
        }
    }
}

/// Participant role enum
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum ParticipantRole {
    Owner,
    Member,
}

impl ParticipantRole {
    pub fn as_str(&self) -> &str {
        match self {
            ParticipantRole::Owner => "owner",
            ParticipantRole::Member => "member",
        }
    }
}

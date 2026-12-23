use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::FromRow;
use uuid::Uuid;

/// Database model for conversations
#[derive(Debug, Serialize, Deserialize, FromRow, Clone)]
pub struct Conversation {
    pub id: Uuid,
    pub participant1_id: Uuid,
    pub participant2_id: Uuid,
    pub conversation_type: String, // 'user_to_user' or 'user_to_vendor'
    pub store_id: Option<Uuid>,    // For vendor conversations
    pub team_participant_id: Option<Uuid>, // Team member assigned to this conversation (for store conversations)
    pub room_name: Option<String>,         // LiveKit room name (e.g., "chat-{conversation_id}")
    pub encryption_key_id: Option<Uuid>,   // Reference to encryption key
    pub last_message_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Conversation type enum
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ConversationType {
    #[serde(rename = "user_to_user")]
    UserToUser,
    #[serde(rename = "user_to_vendor")]
    UserToVendor,
}

impl ConversationType {
    pub fn as_str(&self) -> &str {
        match self {
            ConversationType::UserToUser => "user_to_user",
            ConversationType::UserToVendor => "user_to_vendor",
        }
    }
}

/// Database model for conversation encryption keys
#[derive(Debug, Serialize, Deserialize, FromRow, Clone)]
pub struct ConversationEncryptionKey {
    pub id: Uuid,
    pub conversation_id: Uuid,
    pub key_encrypted_for_user1: String, // Key encrypted with user1's public key
    pub key_encrypted_for_user2: String, // Key encrypted with user2's public key
    pub key_version: i32,                // For key rotation
    pub created_at: DateTime<Utc>,
}

/// DTO for conversation with participant information
#[derive(Debug, Serialize, Deserialize)]
pub struct ConversationDto {
    pub id: Uuid,
    pub participant1_id: Uuid,
    pub participant2_id: Uuid,
    pub conversation_type: String,
    pub store_id: Option<Uuid>,
    pub room_name: Option<String>,
    pub last_message_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    // Participant information
    pub other_participant_id: Uuid,
    pub other_participant_name: Option<String>,
    pub other_participant_full_name: Option<String>,
    pub other_participant_profile_image_url: Option<String>,
    // Store information (if vendor conversation)
    pub store_name: Option<String>,
    pub store_logo_url: Option<String>,
    // Last message preview
    pub last_message_preview: Option<String>,
    pub last_message_type: Option<String>,
    pub last_message_created_at: Option<DateTime<Utc>>,
    pub unread_count: i64,
    // Assignment information
    pub is_assigned_to_me: Option<bool>,
    pub assignment_type: Option<String>, // 'auto' or 'manual'
    pub assigned_at: Option<DateTime<Utc>>,
    // Group information
    pub is_group: bool,
    pub group_id: Option<Uuid>,
    pub group_name: Option<String>,
    pub group_image_url: Option<String>,
}

/// Request DTO for broadcasting a message to multiple recipients (store owners only)
#[derive(Debug, Deserialize)]
pub struct SendBroadcastRequest {
    pub store_id: Uuid,
    pub recipient_ids: Vec<Uuid>,
    pub message_text: String,
}

/// Request DTO for sending a text message
#[derive(Debug, Deserialize)]
pub struct SendMessageRequest {
    pub conversation_id: Option<Uuid>, // If None, create new conversation
    pub group_conversation_id: Option<Uuid>,
    #[serde(default)]
    pub recipient_id: Option<Uuid>, // Optional - will be resolved from store_id if not provided
    #[serde(default)]
    pub store_id: Option<Uuid>, // Optional - if provided, will auto-resolve to owner_id
    #[serde(default)]
    pub keyword_id: Option<Uuid>, // Optional - when set (and no store_id/recipient_id), start a keyword-based queue chat
    #[serde(default)]
    pub store_category_id: Option<i32>, // Optional - when set (and no store_id/recipient_id/keyword_id), start a category-based queue chat
    /// Message type hint. When omitted, defaults to "text".
    /// For cart snapshots, frontend should set this to "cart" and provide a valid `cart` payload.
    #[serde(default)]
    pub message_type: Option<String>,
    /// Structured cart payload for `message_type = "cart"`.
    /// This is a JSON blob built by the frontend from its local cart state.
    #[serde(default)]
    pub cart: Option<Value>,
    /// For `message_type = "custom"`: event type (e.g. "cart_product").
    #[serde(default)]
    pub custom_event_type: Option<String>,
    /// For `message_type = "custom"`: arbitrary JSON payload (e.g. product_name, price, image_url).
    #[serde(default)]
    pub custom_payload: Option<Value>,
    /// Plain text content for traditional chat messages.
    /// For structured types like "cart", this can be empty or a short summary.
    #[serde(default)]
    pub message_text: String,
}

/// Response DTO for conversation list
#[derive(Debug, Serialize)]
pub struct ConversationListResponse {
    pub conversations: Vec<ConversationDto>,
    pub total_count: i64,
}

impl From<Conversation> for ConversationDto {
    fn from(conversation: Conversation) -> Self {
        Self {
            id: conversation.id,
            participant1_id: conversation.participant1_id,
            participant2_id: conversation.participant2_id,
            conversation_type: conversation.conversation_type,
            store_id: conversation.store_id,
            room_name: conversation.room_name,
            last_message_at: conversation.last_message_at,
            created_at: conversation.created_at,
            updated_at: conversation.updated_at,
            // These will be populated by the service layer
            other_participant_id: conversation.participant2_id, // Default, will be set correctly
            other_participant_name: None,
            other_participant_full_name: None,
            other_participant_profile_image_url: None,
            store_name: None,
            store_logo_url: None,
            last_message_preview: None,
            last_message_type: None,
            last_message_created_at: None,
            unread_count: 0,
            is_assigned_to_me: None,
            assignment_type: None,
            assigned_at: None,
            is_group: false,
            group_id: None,
            group_name: None,
            group_image_url: None,
        }
    }
}

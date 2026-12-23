use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sqlx::FromRow;
use uuid::Uuid;

use super::instant_product::InstantProductMessageDto;
use super::instant_service::InstantServiceMessageDto;

/// Message type enum
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MessageType {
    #[serde(rename = "text")]
    Text,
    #[serde(rename = "image")]
    Image,
    #[serde(rename = "audio")]
    Audio,
    #[serde(rename = "video")]
    Video,
    #[serde(rename = "file")]
    File,
    #[serde(rename = "document")]
    Document,
    #[serde(rename = "location_sharing")]
    LocationSharing,
    #[serde(rename = "instant_product")]
    InstantProduct,
    /// Snapshot of an existing catalog product
    #[serde(rename = "product")]
    Product,
    #[serde(rename = "money_request")]
    MoneyRequest,
    #[serde(rename = "money_sent")]
    MoneySent,
    #[serde(rename = "cart")]
    Cart,
    #[serde(rename = "custom")]
    Custom,
}

impl MessageType {
    pub fn as_str(&self) -> &str {
        match self {
            MessageType::Text => "text",
            MessageType::Image => "image",
            MessageType::Audio => "audio",
            MessageType::Video => "video",
            MessageType::File => "file",
            MessageType::Document => "document",
            MessageType::LocationSharing => "location_sharing",
            MessageType::InstantProduct => "instant_product",
            MessageType::Product => "product",
            MessageType::MoneyRequest => "money_request",
            MessageType::MoneySent => "money_sent",
            MessageType::Cart => "cart",
            MessageType::Custom => "custom",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s {
            "text" => MessageType::Text,
            "image" => MessageType::Image,
            "audio" => MessageType::Audio,
            "video" => MessageType::Video,
            "file" => MessageType::File,
            "document" => MessageType::Document,
            "location_sharing" => MessageType::LocationSharing,
            "instant_product" => MessageType::InstantProduct,
            "product" => MessageType::Product,
            "money_request" => MessageType::MoneyRequest,
            "money_sent" => MessageType::MoneySent,
            "cart" => MessageType::Cart,
            "custom" => MessageType::Custom,
            _ => MessageType::Text, // Default to text
        }
    }
}

/// Payload for custom WebSocket messages stored as chat messages
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct CustomMessagePayload {
    pub event_type: String,
    pub payload: Value,
}

/// Database model for messages
#[derive(Debug, Serialize, Deserialize, FromRow, Clone)]
pub struct Message {
    pub id: Uuid,
    pub conversation_id: Option<Uuid>,
    pub group_conversation_id: Option<Uuid>,
    pub sender_id: Uuid,
    pub encrypted_message: Option<String>, // For text messages (encrypted)
    pub encrypted_file_data: Option<String>, // For file messages (encrypted file metadata)
    pub message_type: String,              // 'text', 'image', 'audio', 'video', 'file', 'document'
    pub file_name: Option<String>,
    pub file_size: Option<i64>,            // Size in bytes
    pub mime_type: Option<String>,         // e.g., 'image/jpeg', 'audio/mpeg', 'video/mp4'
    pub file_url: Option<String>,          // URL to stored file (Cloudflare or similar)
    pub file_duration: Option<i32>,        // For audio/video (in seconds)
    pub thumbnail_url: Option<String>,     // For videos/images
    pub nonce: String,                     // For AES-GCM encryption
    pub livekit_stream_id: Option<String>, // Track if sent via LiveKit
    // Reply metadata
    pub reply_to_message_id: Option<Uuid>,
    pub reply_preview_text: Option<String>,
    pub reply_preview_type: Option<String>,
    pub reply_sender_id: Option<Uuid>,
    pub reply_sender_name: Option<String>,
    // Forward tracking
    pub is_forwarded: bool,
    pub original_message_id: Option<Uuid>,
    // Edit/Delete tracking
    pub edited_at: Option<DateTime<Utc>>,
    pub is_deleted: bool,
    pub deleted_at: Option<DateTime<Utc>>,
    pub read_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

/// Payload for money_request / money_sent messages (hydrated from payment_requests)
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct MoneyMessagePayload {
    pub payment_request_id: Uuid,
    pub amount: f64,
    pub status: String, // pending, approved, rejected
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// DTO for messages with decrypted content
#[derive(Debug, Serialize, Deserialize)]
pub struct MessageDto {
    pub id: Uuid,
    pub conversation_id: Option<Uuid>,
    pub group_conversation_id: Option<Uuid>,
    pub sender_id: Uuid,
    pub message_text: Option<String>, // Decrypted text message
    pub message_type: String,
    // File metadata (for non-text messages)
    pub file_name: Option<String>,
    pub file_url: Option<String>,
    pub file_size: Option<i64>,
    pub mime_type: Option<String>,
    pub file_duration: Option<i32>,    // For audio/video
    pub thumbnail_url: Option<String>, // For videos/images
    pub livekit_stream_id: Option<String>,
    // Reply metadata
    pub reply_to: Option<ReplyMetadata>,
    pub is_forwarded: bool,
    // Edit/Delete tracking
    pub edited_at: Option<DateTime<Utc>>,
    pub is_deleted: bool,
    pub deleted_at: Option<DateTime<Utc>>,
    pub read_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    // Sender information
    pub sender_name: Option<String>,
    pub sender_full_name: Option<String>,
    pub sender_profile_image_url: Option<String>,
    /// For group messages: true if all participants (except sender) have read the message
    #[serde(skip_serializing_if = "Option::is_none")]
    pub read_by_all: Option<bool>,
    /// Set for message_type money_request or money_sent
    #[serde(skip_serializing_if = "Option::is_none")]
    pub money: Option<MoneyMessagePayload>,
    /// Set for message_type instant_product or product
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instant_product: Option<InstantProductMessageDto>,
    /// Set for message_type instant_service or service
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instant_service: Option<InstantServiceMessageDto>,
    /// Set for message_type custom
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_payload: Option<CustomMessagePayload>,
}

/// Metadata for replied messages
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct ReplyMetadata {
    pub message_id: Uuid,
    pub preview_text: Option<String>,
    pub message_type: String,
    pub sender_id: Uuid,
    pub sender_name: Option<String>,
}

/// Request DTO for sending a file message
#[derive(Debug, Deserialize)]
pub struct SendFileMessageRequest {
    pub conversation_id: Option<Uuid>,
    pub group_conversation_id: Option<Uuid>,
    #[serde(default)]
    pub recipient_id: Option<Uuid>, // Optional - will be resolved from store_id if not provided
    #[serde(default)]
    pub store_id: Option<Uuid>, // Optional - if provided, will auto-resolve to owner_id
    pub file_name: String,
    pub file_size: u64,
    pub mime_type: String,
    pub file_url: String,              // URL after upload to Cloudflare
    pub thumbnail_url: Option<String>, // For images/videos
}

/// Request DTO for sending an audio message
#[derive(Debug, Deserialize)]
pub struct SendAudioMessageRequest {
    pub conversation_id: Option<Uuid>,
    pub group_conversation_id: Option<Uuid>,
    #[serde(default)]
    pub recipient_id: Option<Uuid>, // Optional - will be resolved from store_id if not provided
    #[serde(default)]
    pub store_id: Option<Uuid>, // Optional - if provided, will auto-resolve to owner_id
    pub audio_url: String,             // URL after upload to Cloudflare
    pub duration_seconds: Option<i32>,
    pub file_size: u64,
    pub mime_type: String,
}

/// Request DTO for marking messages as read
#[derive(Debug, Deserialize)]
pub struct MarkMessagesReadRequest {
    #[serde(default)]
    pub message_ids: Vec<Uuid>,
}

/// Request DTO for sending a reply message
#[derive(Debug, Deserialize)]
pub struct SendReplyMessageRequest {
    pub conversation_id: Option<Uuid>,
    pub group_conversation_id: Option<Uuid>,
    #[serde(default)]
    pub recipient_id: Option<Uuid>, // Optional - will be resolved from store_id if not provided
    #[serde(default)]
    pub store_id: Option<Uuid>, // Optional - if provided, will auto-resolve to owner_id
    pub message_text: String,
    pub reply_to_message_id: Uuid, // Required - ID of message being replied to
}

/// Request DTO for forwarding messages
#[derive(Debug, Deserialize)]
pub struct ForwardMessageRequest {
    pub message_id: Uuid,
    #[serde(default)]
    pub recipient_ids: Option<Vec<Uuid>>, // User IDs to forward to
    #[serde(default)]
    pub store_ids: Option<Vec<Uuid>>, // Store IDs to forward to (will resolve to owner_ids)
}

/// Request DTO for editing a message
#[derive(Debug, Deserialize)]
pub struct EditMessageRequest {
    /// New plain text content (for text messages). Optional so we can also support
    /// structured edits like cart snapshots.
    #[serde(default)]
    pub message_text: String,
    /// Structured cart payload for editing `message_type = "cart"` messages.
    #[serde(default)]
    pub cart: Option<Value>,
    /// For editing `message_type = "custom"` messages: event type (e.g. "cart_product").
    #[serde(default)]
    pub custom_event_type: Option<String>,
    /// For editing `message_type = "custom"` messages: arbitrary JSON payload.
    #[serde(default)]
    pub custom_payload: Option<Value>,
}

/// Request DTO for deleting a message
#[derive(Debug, Deserialize)]
pub struct DeleteMessageRequest {
    // No fields needed - message_id comes from path parameter
}

impl From<Message> for MessageDto {
    fn from(message: Message) -> Self {
        // Build reply metadata if present
        let reply_to = if let Some(reply_to_id) = message.reply_to_message_id {
            Some(ReplyMetadata {
                message_id: reply_to_id,
                preview_text: message.reply_preview_text.clone(),
                message_type: message
                    .reply_preview_type
                    .clone()
                    .unwrap_or_else(|| "text".to_string()),
                sender_id: message.reply_sender_id.unwrap_or_default(),
                sender_name: message.reply_sender_name.clone(),
            })
        } else {
            None
        };

        Self {
            id: message.id,
            conversation_id: message.conversation_id,
            group_conversation_id: message.group_conversation_id,
            sender_id: message.sender_id,
            message_text: None, // Will be decrypted by service layer
            message_type: message.message_type,
            file_name: message.file_name,
            file_url: message.file_url,
            file_size: message.file_size,
            mime_type: message.mime_type,
            file_duration: message.file_duration,
            thumbnail_url: message.thumbnail_url,
            livekit_stream_id: message.livekit_stream_id,
            reply_to,
            is_forwarded: message.is_forwarded,
            edited_at: message.edited_at,
            is_deleted: message.is_deleted,
            deleted_at: message.deleted_at,
            read_at: message.read_at,
            created_at: message.created_at,
            // These will be populated by the service layer
            sender_name: None,
            sender_full_name: None,
            sender_profile_image_url: None,
            read_by_all: None,
            money: None,
            instant_product: None,
            instant_service: None,
            custom_payload: None,
        }
    }
}

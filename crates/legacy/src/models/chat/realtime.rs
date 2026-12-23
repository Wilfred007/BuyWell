use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Database model for message reactions
#[derive(Debug, Clone, Serialize, Deserialize, sqlx::FromRow)]
pub struct MessageReaction {
    pub id: Uuid,
    pub message_id: Uuid,
    pub user_id: Uuid,
    pub reaction: String, // Emoji unicode (e.g., "❤️", "👍")
    pub created_at: DateTime<Utc>,
}

/// DTO for reaction with user info
#[derive(Debug, Serialize, Deserialize)]
pub struct ReactionDto {
    pub id: Uuid,
    pub reaction: String,
    pub user_id: Uuid,
    pub user_name: Option<String>,
    pub created_at: DateTime<Utc>,
}

/// Summary of reactions for a message (grouped by emoji)
#[derive(Debug, Serialize, Deserialize)]
pub struct ReactionSummary {
    pub reaction: String,
    pub count: i32,
    pub user_ids: Vec<Uuid>,
}

/// Request to add a reaction to a message
#[derive(Debug, Serialize, Deserialize)]
pub struct AddReactionRequest {
    pub reaction: String, // e.g., "❤️", "👍", "😂", "🔥"
}

/// Request to remove a reaction from a message
#[derive(Debug, Serialize, Deserialize)]
pub struct RemoveReactionRequest {
    pub reaction: String,
}

/// Typing indicator request
#[derive(Debug, Serialize, Deserialize)]
pub struct TypingIndicatorRequest {
    pub is_typing: bool,
}

/// Typing indicator payload for real-time delivery
#[derive(Debug, Serialize, Deserialize)]
pub struct TypingIndicatorPayload {
    pub conversation_id: Uuid,
    pub user_id: Uuid,
    pub user_name: Option<String>,
    pub is_typing: bool,
}

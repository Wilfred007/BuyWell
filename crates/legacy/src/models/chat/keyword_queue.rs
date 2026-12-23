use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

/// Status of a keyword/category chat request.
#[derive(Debug, Serialize, Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum KeywordCategoryChatRequestStatus {
    Pending,
    Assigned,
    Expired,
    Cancelled,
}

impl KeywordCategoryChatRequestStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            KeywordCategoryChatRequestStatus::Pending => "pending",
            KeywordCategoryChatRequestStatus::Assigned => "assigned",
            KeywordCategoryChatRequestStatus::Expired => "expired",
            KeywordCategoryChatRequestStatus::Cancelled => "cancelled",
        }
    }
}

impl From<&str> for KeywordCategoryChatRequestStatus {
    fn from(value: &str) -> Self {
        match value {
            "assigned" => KeywordCategoryChatRequestStatus::Assigned,
            "expired" => KeywordCategoryChatRequestStatus::Expired,
            "cancelled" => KeywordCategoryChatRequestStatus::Cancelled,
            _ => KeywordCategoryChatRequestStatus::Pending,
        }
    }
}

/// DB model for a keyword/category based chat request.
#[derive(Debug, Serialize, Deserialize, FromRow, Clone)]
pub struct KeywordCategoryChatRequest {
    pub id: Uuid,
    pub user_id: Uuid,
    pub keyword_id: Option<Uuid>,
    pub store_category_id: Option<i32>,
    pub initial_message_text: String,
    pub status: String,
    pub assigned_store_id: Option<Uuid>,
    pub conversation_id: Option<Uuid>,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// DB model for a notified target store for a given request.
#[derive(Debug, Serialize, Deserialize, FromRow, Clone)]
pub struct KeywordCategoryChatRequestTarget {
    pub id: Uuid,
    pub request_id: Uuid,
    pub store_id: Uuid,
    pub score: f64,
    pub notified_at: DateTime<Utc>,
    pub response_status: String,
    pub responded_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

/// API DTO returned to clients for a keyword/category request.
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct KeywordCategoryChatRequestDto {
    pub id: Uuid,
    pub status: KeywordCategoryChatRequestStatus,
    pub user_id: Uuid,
    pub keyword_id: Option<Uuid>,
    pub store_category_id: Option<i32>,
    pub initial_message_text: String,
    pub expires_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub assigned_store_id: Option<Uuid>,
    pub conversation_id: Option<Uuid>,
    /// Optional display info for keyword/category so the client can show
    /// the right name and image.
    pub keyword_name: Option<String>,
    pub keyword_image_url: Option<String>,
    /// Target store ID for this request (when listing incoming requests for a vendor).
    /// This tells the vendor which of their stores this request targets.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_store_id: Option<Uuid>,
}

impl From<KeywordCategoryChatRequest> for KeywordCategoryChatRequestDto {
    fn from(req: KeywordCategoryChatRequest) -> Self {
        Self {
            id: req.id,
            status: KeywordCategoryChatRequestStatus::from(req.status.as_str()),
            user_id: req.user_id,
            keyword_id: req.keyword_id,
            store_category_id: req.store_category_id,
            initial_message_text: req.initial_message_text,
            expires_at: req.expires_at,
            created_at: req.created_at,
            updated_at: req.updated_at,
            assigned_store_id: req.assigned_store_id,
            conversation_id: req.conversation_id,
            keyword_name: None,
            keyword_image_url: None,
            target_store_id: None,
        }
    }
}

/// Request payload when a customer starts a keyword/category chat.
#[derive(Debug, Deserialize)]
pub struct StartKeywordChatRequest {
    /// Keyword ID for this request (preferred for matching).
    pub keyword_id: Option<Uuid>,
    /// Store category id for category-level requests without a specific keyword.
    pub store_category_id: Option<i32>,
    /// The first message the customer sends.
    pub message_text: String,
    /// Optional location to help ranking (if available).
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
}

/// Request payload when a vendor accepts a keyword/category chat request.
#[derive(Debug, Deserialize)]
pub struct AcceptKeywordChatRequest {
    /// The store accepting the request.
    pub store_id: Uuid,
    /// The message the vendor wants to send as their first response.
    pub message_text: String,
}

/// Request payload when a vendor declines a keyword/category chat request.
#[derive(Debug, Deserialize)]
pub struct DeclineChatRequestPayload {
    /// The store declining the request.
    pub store_id: Uuid,
}

/// A message within a keyword/category chat request (before vendor accepts).
#[derive(Debug, Serialize, Deserialize, FromRow, Clone)]
pub struct KeywordCategoryChatRequestMessage {
    pub id: Uuid,
    pub request_id: Uuid,
    pub message_text: String,
    pub created_at: DateTime<Utc>,
}

/// Request payload for adding a message to an existing request.
#[derive(Debug, Deserialize)]
pub struct AddMessageToRequestPayload {
    pub message_text: String,
}

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize, FromRow, Clone)]
pub struct GroupConversation {
    pub id: Uuid,
    pub contact_group_id: Uuid,
    pub room_name: Option<String>,
    pub last_message_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct GroupConversationDto {
    pub id: Uuid,
    pub contact_group_id: Uuid,
    pub group_name: String,
    pub group_image_url: Option<String>,
    pub last_message_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    // Last message preview
    pub last_message_preview: Option<String>,
    pub last_message_type: Option<String>,
    pub last_message_created_at: Option<DateTime<Utc>>,
    pub unread_count: i64,
}

impl From<GroupConversation> for GroupConversationDto {
    fn from(gc: GroupConversation) -> Self {
        Self {
            id: gc.id,
            contact_group_id: gc.contact_group_id,
            group_name: String::new(), // Will be populated by service
            group_image_url: None,     // Will be populated by service
            last_message_at: gc.last_message_at,
            created_at: gc.created_at,
            updated_at: gc.updated_at,
            last_message_preview: None,
            last_message_type: None,
            last_message_created_at: None,
            unread_count: 0,
        }
    }
}

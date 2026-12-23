use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value as JsonValue;
use uuid::Uuid;
use validator::Validate;

#[derive(Debug, Serialize, Deserialize, sqlx::Type, PartialEq, Eq, Copy, Clone)]
#[sqlx(type_name = "varchar")]
pub enum AuditAction {
    #[sqlx(rename = "CREATE")]
    Create,
    #[sqlx(rename = "UPDATE")]
    Update,
    #[sqlx(rename = "DELETE")]
    Delete,
    #[sqlx(rename = "CLONE")]
    Clone,
    #[sqlx(rename = "INVITE")]
    Invite,
    #[sqlx(rename = "REMOVE")]
    Remove,
    #[sqlx(rename = "LOGIN")]
    Login,
    #[sqlx(rename = "EXPORT")]
    Export,
}

impl AuditAction {
    pub fn as_str(&self) -> &str {
        match self {
            AuditAction::Create => "CREATE",
            AuditAction::Update => "UPDATE",
            AuditAction::Delete => "DELETE",
            AuditAction::Clone => "CLONE",
            AuditAction::Invite => "INVITE",
            AuditAction::Remove => "REMOVE",
            AuditAction::Login => "LOGIN",
            AuditAction::Export => "EXPORT",
        }
    }
}

#[derive(Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct StoreAuditLog {
    pub id: Uuid,
    pub store_id: Uuid,
    pub user_id: Uuid,
    pub action: AuditAction,
    pub entity_type: String,     // Changed from resource_type
    pub entity_id: Option<Uuid>, // Changed from resource_id
    pub old_values: Option<JsonValue>,
    pub new_values: Option<JsonValue>,
    pub ip_address: Option<String>,
    pub user_agent: Option<String>,
    pub metadata: Option<JsonValue>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, Validate)]
pub struct AuditLogQuery {
    pub store_id: Option<Uuid>,
    pub user_id: Option<Uuid>,
    pub action: Option<String>,
    pub resource_type: Option<String>,
    pub start_date: Option<DateTime<Utc>>,
    pub end_date: Option<DateTime<Utc>>,
    #[validate(range(min = 1, max = 100))]
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AuditLogDto {
    pub id: Uuid,
    pub store_id: Uuid,
    pub store_name: String,
    pub user_id: Uuid,
    pub user_name: String,
    pub user_phone: Option<String>,
    pub action: String,
    pub entity_type: String,
    pub entity_id: Option<Uuid>,
    pub old_values: Option<JsonValue>,
    pub new_values: Option<JsonValue>,
    pub ip_address: Option<String>,
    pub user_agent: Option<String>,
    pub metadata: Option<JsonValue>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AuditLogListResponse {
    pub logs: Vec<AuditLogDto>,
    pub total_count: i64,
    pub has_more: bool,
}

#[derive(Debug, Deserialize, Validate)]
pub struct AuditLogCreateRequest {
    pub store_id: Uuid,
    pub user_id: Uuid,
    pub action: AuditAction,
    pub entity_type: String,
    pub entity_id: Option<Uuid>,
    pub old_values: Option<JsonValue>,
    pub new_values: Option<JsonValue>,
    pub ip_address: Option<String>,
    pub user_agent: Option<String>,
    pub metadata: Option<JsonValue>,
}

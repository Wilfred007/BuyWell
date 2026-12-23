use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct AuditLogAccess {
    pub id: Uuid,
    pub user_id: Uuid,
    pub store_id: Uuid,
    pub log_ids: Vec<Uuid>,
    pub access_type: String, 
    pub access_reason: Option<String>,
    pub ip_address: Option<String>,
    pub user_agent: Option<String>,
    pub accessed_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize)]
pub struct AuditLogAccessCreateRequest {
    pub user_id: Uuid,
    pub store_id: Uuid,
    pub log_ids: Vec<Uuid>,
    pub access_reason: Option<String>,
    pub ip_address: Option<String>,
    pub user_agent: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AuditLogAccessDto {
    pub id: Uuid,
    pub user_id: Uuid,
    pub user_name: String,
    pub user_email: String,
    pub store_id: Uuid,
    pub store_name: String,
    pub log_count: i32,
    pub access_reason: Option<String>,
    pub ip_address: Option<String>,
    pub user_agent: Option<String>,
    pub accessed_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AuditLogAccessListResponse {
    pub accesses: Vec<AuditLogAccessDto>,
    pub total_count: i64,
}
use crate::models::product::ProductBrief;
use crate::models::service::ServiceBrief;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use validator::Validate;

#[derive(Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct Group {
    pub id: i32,
    pub name: String,
    pub description: Option<String>,
    pub store_id: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, Validate)]
pub struct CreateGroupRequest {
    #[validate(length(min = 1, message = "Name is required"))]
    pub name: String,
    pub description: Option<String>,
    pub product_ids: Option<Vec<i32>>,
    pub service_ids: Option<Vec<i32>>,
}

#[derive(Debug, Serialize, Deserialize, Validate)]
pub struct UpdateGroupRequest {
    #[validate(length(min = 1, message = "Name must not be empty if provided"))]
    pub name: Option<String>,
    pub description: Option<String>,
    pub product_ids: Option<Vec<i32>>,
    pub service_ids: Option<Vec<i32>>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GroupResponse {
    pub id: i32,
    pub name: String,
    pub description: Option<String>,
    pub products: Vec<ProductBrief>,
    pub services: Vec<ServiceBrief>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GroupsListResponse {
    pub groups: Vec<GroupResponse>,
    pub total: i64,
    pub page: i64,
    pub limit: i64,
}

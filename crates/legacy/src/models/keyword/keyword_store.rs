use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use validator::Validate;

#[derive(Debug, Serialize, Deserialize, sqlx::FromRow, Clone)]
pub struct KeywordStore {
    pub id: Uuid,
    pub keyword_id: Uuid,
    pub store_id: Uuid,
    pub relevance_score: f64,
    pub assignment_type: String,   // 'automatic' or 'manual'
    pub assigned_by: Option<Uuid>, // admin ID for manual assignments
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, Validate)]
pub struct KeywordStoreAssignRequest {
    #[validate(range(
        min = 0.0,
        max = 1.0,
        message = "Relevance score must be between 0.0 and 1.0"
    ))]
    pub relevance_score: Option<f64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct KeywordStoreResponse {
    pub id: Uuid,
    pub keyword_id: Uuid,
    pub store_id: Uuid,
    pub relevance_score: f64,
    pub assignment_type: String,
    pub assigned_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StoreKeywordListResponse {
    pub store_id: Uuid,
    pub keywords: Vec<StoreKeywordInfo>,
    pub total_keywords: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StoreKeywordInfo {
    pub keyword_id: Uuid,
    pub keyword_name: String,
    pub keyword_category_name: String, // Name from store_category_mappings
    pub keyword_icon: Option<String>,
    pub relevance_score: f64,
    pub assignment_type: String,
    pub assigned_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct KeywordStoreListResponse {
    pub keyword_id: Uuid,
    pub stores: Vec<KeywordStoreInfo>,
    pub total_stores: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct KeywordStoreInfo {
    pub store_id: Uuid,
    pub store_name: String,
    pub store_description: Option<String>,
    pub store_address: Option<String>,
    pub store_rating: Option<f64>,
    pub relevance_score: f64,
    pub assignment_type: String,
    pub distance_km: Option<f64>,
    pub is_open: bool,
    pub verified: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct BulkKeywordStoreAssignRequest {
    pub keyword_ids: Vec<Uuid>,
    pub relevance_score: Option<f64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct BulkKeywordStoreAssignResponse {
    pub store_id: Uuid,
    pub assigned: Vec<KeywordStoreResponse>,
    pub failed: Vec<BulkAssignError>,
    pub total_assigned: i32,
    pub total_failed: i32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct BulkAssignError {
    pub keyword_id: Uuid,
    pub keyword_name: String,
    pub error: String,
}

impl From<KeywordStore> for KeywordStoreResponse {
    fn from(keyword_store: KeywordStore) -> Self {
        Self {
            id: keyword_store.id,
            keyword_id: keyword_store.keyword_id,
            store_id: keyword_store.store_id,
            relevance_score: keyword_store.relevance_score,
            assignment_type: keyword_store.assignment_type,
            assigned_by: keyword_store.assigned_by,
            created_at: keyword_store.created_at,
            updated_at: keyword_store.updated_at,
        }
    }
}

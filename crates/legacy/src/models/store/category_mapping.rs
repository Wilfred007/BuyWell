use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

/// Store category mapping model - simplified store categorization
#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct StoreCategoryMapping {
    pub id: i32,
    pub name: String,
    pub description: Option<String>,
    pub icon: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Request model for creating a new store category mapping
#[derive(Debug, Serialize, Deserialize)]
pub struct CreateStoreCategoryMappingRequest {
    pub name: String,
    pub description: Option<String>,
    pub icon: Option<String>,
}

/// Request model for updating a store category mapping
#[derive(Debug, Serialize, Deserialize)]
pub struct UpdateStoreCategoryMappingRequest {
    pub name: Option<String>,
    pub description: Option<String>,
    pub icon: Option<String>,
}

/// Response model for store category mapping
#[derive(Debug, Serialize, Deserialize)]
pub struct StoreCategoryMappingResponse {
    pub id: i32,
    pub name: String,
    pub description: Option<String>,
    pub icon: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Response model for listing store category mappings
#[derive(Debug, Serialize, Deserialize)]
pub struct StoreCategoryMappingsListResponse {
    pub mappings: Vec<StoreCategoryMappingResponse>,
    pub total: i64,
}

impl From<StoreCategoryMapping> for StoreCategoryMappingResponse {
    fn from(mapping: StoreCategoryMapping) -> Self {
        StoreCategoryMappingResponse {
            id: mapping.id,
            name: mapping.name,
            description: mapping.description,
            icon: mapping.icon,
            created_at: mapping.created_at,
            updated_at: mapping.updated_at,
        }
    }
}

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

/// Database model for user categories (personal categories)
#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct UserCategory {
    pub id: i32,
    pub user_id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub icon: Option<String>,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
}

/// Request model for creating a new user category
#[derive(Debug, Serialize, Deserialize)]
pub struct CreateUserCategoryRequest {
    pub name: String,
    pub description: Option<String>,
    pub icon: Option<String>,
}

/// Request model for updating a user category
#[derive(Debug, Serialize, Deserialize)]
pub struct UpdateUserCategoryRequest {
    pub name: Option<String>,
    pub description: Option<String>,
    pub icon: Option<String>,
}

/// Response model for user category
#[derive(Debug, Serialize, Deserialize)]
pub struct UserCategoryResponse {
    pub id: i32,
    pub name: String,
    pub description: Option<String>,
    pub icon: Option<String>,
    pub icon_url: Option<String>,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
}

/// Response model for list of user categories
#[derive(Debug, Serialize, Deserialize)]
pub struct UserCategoriesListResponse {
    pub categories: Vec<UserCategoryResponse>,
    pub total: i64,
}

/// Combined category response that can represent both system and user categories
#[derive(Debug, Serialize, Deserialize)]
pub struct CombinedCategoryResponse {
    pub id: i32,
    pub name: String,
    pub description: Option<String>,
    pub icon: Option<String>,
    pub icon_url: Option<String>,
    pub category_type: String, // "system" or "user"
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
}

/// Enhanced store category assignment that supports both system and user categories
#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct StoreCategoryAssignment {
    pub id: i32,
    pub store_id: Uuid,
    pub category_id: Option<i32>,
    pub user_category_id: Option<i32>,
    pub category_type: String,
    pub created_at: Option<DateTime<Utc>>,
}

/// Request for assigning categories to a store (supports both system and user categories)
#[derive(Debug, Serialize, Deserialize)]
pub struct AssignCategoriesRequest {
    pub system_category_ids: Option<Vec<i32>>,
    pub user_category_ids: Option<Vec<i32>>,
}

impl From<UserCategory> for UserCategoryResponse {
    fn from(category: UserCategory) -> Self {
        let config = crate::config::Config::from_env();
        let delivery_url = &config.cloudflare.delivery_url;

        let icon_url = category
            .icon
            .as_ref()
            .map(|id| format!("{}/{}/public", delivery_url, id));

        Self {
            id: category.id,
            name: category.name,
            description: category.description,
            icon: category.icon,
            icon_url,
            created_at: category.created_at,
            updated_at: category.updated_at,
        }
    }
}

impl From<UserCategory> for CombinedCategoryResponse {
    fn from(category: UserCategory) -> Self {
        let config = crate::config::Config::from_env();
        let delivery_url = &config.cloudflare.delivery_url;

        let icon_url = category
            .icon
            .as_ref()
            .map(|id| format!("{}/{}/public", delivery_url, id));

        Self {
            id: category.id,
            name: category.name,
            description: category.description,
            icon: category.icon,
            icon_url,
            category_type: "user".to_string(),
            created_at: category.created_at,
            updated_at: category.updated_at,
        }
    }
}

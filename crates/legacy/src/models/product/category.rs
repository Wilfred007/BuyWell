use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct ProductCategory {
    pub id: i32,
    pub name: String,
    pub description: Option<String>,
    pub icon: Option<String>, // Image path for category icon
    pub is_active: bool,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AddLabelResponse {
    pub id: i32,
    pub category_id: i32,
    pub label: String,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
}

// Request and response models for product categories
#[derive(Debug, Serialize, Deserialize)]
pub struct CreateCategoryRequest {
    pub name: String,
    pub description: Option<String>,
    pub icon: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct UpdateCategoryRequest {
    pub name: Option<String>,
    pub description: Option<String>,
    pub icon: Option<String>,
    pub is_active: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CategoryResponse {
    pub id: i32,
    pub name: String,
    pub description: Option<String>,
    pub icon: Option<String>,
    pub icon_url: Option<String>,
    pub is_active: bool,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CategoriesListResponse {
    pub categories: Vec<CategoryResponse>,
    pub total: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CategoryWithLabels {
    pub id: i32,
    pub name: String,
    pub description: Option<String>,
    pub labels: Vec<String>,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
}

// Removed duplicate - using the more comprehensive version above

/// Request model for adding a new category (admin only)
#[derive(Debug, Serialize, Deserialize)]
pub struct AddCategoryRequest {
    pub name: String,
    pub description: Option<String>,
    pub icon: Option<String>,
}

/// Request model for adding a label to a category (admin only)
#[derive(Debug, Serialize, Deserialize)]
pub struct AddCategoryLabelRequest {
    pub category_id: i32,
    pub label: String,
}

/// Database model for category label
#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct CategoryLabel {
    pub id: i32,
    pub category_id: i32,
    pub label: String,
    pub created_at: Option<DateTime<Utc>>,
    pub updated_at: Option<DateTime<Utc>>,
}

/// Response model for category label
#[derive(Debug, Serialize, Deserialize)]
pub struct CategoryLabelResponse {
    pub id: i32,
    pub category_id: i32,
    pub label: String,
}

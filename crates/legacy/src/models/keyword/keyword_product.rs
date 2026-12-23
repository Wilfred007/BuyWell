use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use validator::Validate;

#[derive(Debug, Serialize, Deserialize, sqlx::FromRow, Clone)]
pub struct KeywordProduct {
    pub id: Uuid,
    pub keyword_id: Uuid,
    pub product_id: Uuid,
    pub relevance_score: f64,
    pub assignment_type: String,   // 'automatic' or 'manual'
    pub assigned_by: Option<Uuid>, // admin ID for manual assignments
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Deserialize, Validate)]
pub struct KeywordProductAssignRequest {
    #[validate(range(
        min = 0.0,
        max = 1.0,
        message = "Relevance score must be between 0.0 and 1.0"
    ))]
    pub relevance_score: Option<f64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct KeywordProductResponse {
    pub id: Uuid,
    pub keyword_id: Uuid,
    pub product_id: Uuid,
    pub relevance_score: f64,
    pub assignment_type: String,
    pub assigned_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ProductKeywordListResponse {
    pub product_id: Uuid,
    pub keywords: Vec<ProductKeywordInfo>,
    pub total_keywords: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ProductKeywordInfo {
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
pub struct KeywordProductListResponse {
    pub keyword_id: Uuid,
    pub products: Vec<KeywordProductInfo>,
    pub total_products: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct KeywordProductInfo {
    pub product_id: Uuid,
    pub product_name: String,
    pub product_description: Option<String>,
    pub product_price: Option<f64>,
    pub product_currency: String,
    pub store_id: Uuid,
    pub store_name: String,
    pub relevance_score: f64,
    pub assignment_type: String,
    pub availability: String,
    pub rating: Option<f64>,
}

impl From<KeywordProduct> for KeywordProductResponse {
    fn from(keyword_product: KeywordProduct) -> Self {
        Self {
            id: keyword_product.id,
            keyword_id: keyword_product.keyword_id,
            product_id: keyword_product.product_id,
            relevance_score: keyword_product.relevance_score,
            assignment_type: keyword_product.assignment_type,
            assigned_by: keyword_product.assigned_by,
            created_at: keyword_product.created_at,
            updated_at: keyword_product.updated_at,
        }
    }
}

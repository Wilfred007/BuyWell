use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;
use validator::Validate;

#[derive(Debug, Serialize, Deserialize, sqlx::FromRow, Clone)]
pub struct Keyword {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub image_url: Option<String>,
    pub icon: Option<String>,
    pub store_category_id: i32,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, Validate, Clone)]
pub struct KeywordCreateRequest {
    #[validate(length(
        min = 1,
        max = 100,
        message = "Name must be between 1 and 100 characters"
    ))]
    pub name: String,

    #[validate(length(max = 1000, message = "Description must not exceed 1000 characters"))]
    pub description: Option<String>,

    #[validate(url(message = "Image URL must be valid"))]
    pub image_url: Option<String>,

    #[validate(length(
        max = 500,
        message = "Icon must not exceed 500 characters (supports UUIDs or emojis)"
    ))]
    pub icon: Option<String>,

    pub store_category_id: i32,

    pub auto_link: Option<bool>, // Whether to automatically link to stores/products
}

#[derive(Debug, Serialize, Deserialize, Validate)]
pub struct KeywordUpdateRequest {
    #[validate(length(
        min = 1,
        max = 100,
        message = "Name must be between 1 and 100 characters"
    ))]
    pub name: Option<String>,

    #[validate(length(max = 1000, message = "Description must not exceed 1000 characters"))]
    pub description: Option<String>,

    #[validate(url(message = "Image URL must be valid"))]
    pub image_url: Option<String>,

    #[validate(length(
        max = 500,
        message = "Icon must not exceed 500 characters (supports UUIDs or emojis)"
    ))]
    pub icon: Option<String>,

    pub store_category_id: Option<i32>,

    pub is_active: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct KeywordResponse {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub image_url: Option<String>,
    pub icon: Option<String>,
    pub store_category_id: i32,
    pub category_name: String, // Name from store_category_mappings
    pub is_active: bool,
    pub total_stores: i64,
    pub total_products: i64,
    pub popularity_score: f64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct KeywordBriefResponse {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub image_url: Option<String>, // Full Cloudflare image URL
    pub store_category_id: i32,
    pub category_name: String, // Name from store_category_mappings
    pub total_stores: i64,
    pub total_products: i64,
    pub popularity_score: f64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct KeywordListResponse {
    pub keywords: Vec<KeywordBriefResponse>,
    pub categories: Vec<KeywordCategoryGroup>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct KeywordCategorizedResponse {
    pub categories: Vec<KeywordCategoryGroup>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct KeywordCategoryGroup {
    pub category_id: i32,
    pub category_name: String,
    pub keywords: Vec<KeywordBriefResponse>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StoreCategoryWithKeywords {
    pub category_id: i32,
    pub category_name: String,
    pub description: Option<String>,
    pub icon: Option<String>,
    pub keywords: Vec<KeywordBriefResponse>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StoreCategoriesWithKeywordsResponse {
    pub categories: Vec<StoreCategoryWithKeywords>,
    pub total_categories: i64,
    pub total_keywords: i64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct KeywordDetailResponse {
    pub keyword: KeywordResponse,
    pub stores: Vec<KeywordStoreResponse>,
    pub products: Vec<KeywordProductResponse>,
    pub reviews: Vec<KeywordReviewResponse>,
    pub total_stores: i64,
    pub total_products: i64,
    pub total_services: i64,
    pub total_reviews: i64,
    pub pagination: KeywordPagination,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct KeywordStoreResponse {
    pub id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub image_url: Option<String>,
    pub address: Option<String>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub distance_km: Option<f64>,
    pub rating: Option<f64>,
    pub total_reviews: i64,
    pub is_open: bool,
    pub response_time_hours: Option<f64>,
    pub relevance_score: f64,
    pub contact_phone: Option<String>,
    pub business_hours: Option<String>,
    pub services: Vec<String>,
    pub verified: bool,
    pub average_price: Option<f64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct KeywordProductResponse {
    pub id: i32,
    pub name: String,
    pub description: Option<String>,
    pub price: Option<f64>,
    pub currency: String,
    pub image_urls: Vec<String>,
    pub store: KeywordProductStoreInfo,
    pub category: Option<String>,
    pub availability: String,
    pub relevance_score: f64,
    pub view_count: i64,
    pub rating: Option<f64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct KeywordProductStoreInfo {
    pub id: Uuid,
    pub name: String,
    pub distance_km: Option<f64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct KeywordReviewResponse {
    pub id: Uuid,
    pub store_id: Uuid,
    pub store_name: String,
    pub user_name: String,
    pub rating: i32,
    pub comment: String,
    pub created_at: DateTime<Utc>,
    pub verified_purchase: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct KeywordPagination {
    pub stores: PaginationInfo,
    pub products: PaginationInfo,
    pub reviews: PaginationInfo,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PaginationInfo {
    pub current_page: i32,
    pub total_pages: i32,
    pub total_items: i64,
    pub items_per_page: i32,
}

#[derive(Debug, Deserialize)]
pub struct KeywordSearchQuery {
    pub q: Option<String>,
    pub category_id: Option<i32>, // Filter by store_category_id
    pub all: Option<bool>,        // If true, return all keywords (ignores category_id)
    pub limit: Option<i32>,
    pub offset: Option<i32>,
    pub sort_by_stores: Option<bool>, // If true, sort categories by total store count (descending)
}

#[derive(Debug, Deserialize)]
pub struct PaginationQuery {
    pub page: Option<i32>,
    pub limit: Option<i32>,
    pub search: Option<String>,
}

#[derive(Debug, Deserialize, Clone)]
pub struct KeywordDetailQuery {
    pub stores_page: Option<i32>,
    pub products_page: Option<i32>,
    pub reviews_page: Option<i32>,
    pub stores_limit: Option<i32>,
    pub products_limit: Option<i32>,
    pub reviews_limit: Option<i32>,
    pub lat: Option<f64>,
    pub lng: Option<f64>,
    pub max_kilometer: Option<f64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct BulkKeywordCreateRequest {
    pub keywords: Vec<KeywordCreateRequest>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct BulkKeywordCreateResponse {
    pub created: Vec<KeywordResponse>,
    pub failed: Vec<BulkKeywordError>,
    pub total_created: i32,
    pub total_failed: i32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct BulkKeywordError {
    pub keyword_name: String,
    pub error: String,
}

// Note: From<Keyword> implementations removed - service layer will need to JOIN
// with store_category_mappings to get category_name

// New response models for separate tab endpoints
#[derive(Debug, Serialize, Deserialize)]
pub struct KeywordProductsResponse {
    pub products: Vec<KeywordProductResponse>,
    pub meta: PaginationMeta,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct KeywordServicesResponse {
    pub services: Vec<KeywordServiceResponse>,
    pub meta: PaginationMeta,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct KeywordReviewsResponse {
    pub reviews: Vec<KeywordReviewResponse>,
    pub meta: PaginationMeta,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct KeywordServiceResponse {
    pub id: i32,
    pub name: String,
    pub description: Option<String>,
    pub price: Option<f64>,
    pub image_url: Option<String>,
    pub store: KeywordProductStoreInfo,
    pub category: Option<String>,
    pub availability: String,
    pub relevance_score: f64,
    pub view_count: i64,
    pub rating: Option<f64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PaginationMeta {
    pub current_page: i32,
    pub last_page: i32,
    pub total: i64,
    pub per_page: i32,
}

// Query params for new endpoints
#[derive(Debug, Deserialize, Clone)]
pub struct ProductsQuery {
    pub page: Option<i32>,
    pub limit: Option<i32>,
    pub product_sort: Option<String>, // price_asc or price_desc
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub rating: Option<String>, // top_rated_only or top_rated_first
}

#[derive(Debug, Deserialize, Clone)]
pub struct ServicesQuery {
    pub page: Option<i32>,
    pub limit: Option<i32>,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub rating: Option<String>, // top_rated_only or top_rated_first
    pub activity: Option<String>, // online or online_recently
}

#[derive(Debug, Deserialize, Clone)]
pub struct ReviewsQuery {
    pub page: Option<i32>,
    pub limit: Option<i32>,
}

// Keyword Suggestion models
#[derive(Debug, Serialize, Deserialize, Validate)]
pub struct SuggestKeywordRequest {
    #[validate(length(
        min = 1,
        max = 255,
        message = "Name must be between 1 and 255 characters"
    ))]
    pub name: String,

    #[validate(length(
        min = 1,
        max = 1000,
        message = "Description must be between 1 and 1000 characters"
    ))]
    pub description: String,

    pub category_id: i32,

    pub suggested_vendors: Option<Vec<String>>, // Optional vendor IDs
}

#[derive(Debug, Serialize, Deserialize, sqlx::FromRow)]
pub struct KeywordSuggestion {
    pub id: Uuid,
    pub user_id: Uuid,
    pub name: String,
    pub description: String,
    pub category_id: i32,
    pub suggested_vendors: Option<serde_json::Value>,
    pub status: String,
    pub reviewed_by: Option<Uuid>,
    pub reviewed_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
}

// Favourite response models
#[derive(Debug, Serialize, Deserialize)]
pub struct FavouriteToggleResponse {
    pub is_favourited: bool,
    pub message: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct FavouriteStatusResponse {
    pub is_favourited: bool,
}

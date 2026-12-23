use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct RecommendationProduct {
    pub id: i32,
    pub price: f64,
    pub user_id: Uuid,
    pub image_url: Option<String>,
    pub store_id: Uuid,
    pub store_name: String,
    pub category: Option<String>,
    #[serde(default)]
    pub rating: f64,
    pub review_count: i32,
    pub is_available: bool,
    pub created_at: DateTime<Utc>,
    pub distance_km: Option<f64>,
    pub relevance_score: Option<f64>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct RecommendationStore {
    pub id: Uuid,
    pub user_id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub image_url: Option<String>,
    #[serde(default)]
    pub rating: f64,
    pub review_count: i32,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
    pub distance_km: Option<f64>,
    pub labels: Vec<String>,
    pub product_count: i32,
    pub relevance_score: Option<f64>,
    pub average_price: Option<f64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RecommendationRequest {
    pub user_id: Uuid,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub max_distance_km: Option<f64>,
    pub max_price: Option<f64>,
    pub category: Option<String>,
    pub labels: Option<Vec<String>>,
    pub limit: Option<i32>,
    pub offset: Option<i32>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct PersonalizedRecommendationRequest {
    pub user_id: Uuid,
    pub latitude: Option<f64>,
    pub longitude: Option<f64>,
    pub max_distance_km: Option<f64>,
    pub limit: Option<i32>,
    pub offset: Option<i32>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RecommendationResponse<T> {
    pub items: Vec<T>,
    pub total_count: i32,
    pub has_more: bool,
    pub recommendation_type: String,
}

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct UserInteractionData {
    pub user_id: Uuid,
    pub product_id: Option<i32>,
    pub store_id: Option<Uuid>,
    pub category: Option<String>,
    pub interaction_type: String,
    pub interaction_count: i64,
    pub last_interaction: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct UserPurchaseHistory {
    pub user_id: Uuid,
    pub product_id: i32,
    pub store_id: Uuid,
    pub category: Option<String>,
    pub purchase_count: i64,
    pub last_purchase: DateTime<Utc>,
    pub total_spent: f64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct FlashSaleProduct {
    pub id: i32,
    pub user_id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub original_price: f64,
    pub sale_price: f64,
    pub discount_percentage: f64,
    pub image_url: Option<String>,
    pub store_id: Uuid,
    pub store_name: String,
    pub sale_end_time: DateTime<Utc>,
    pub stock_remaining: Option<i32>,
    pub is_available: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct TrendingProduct {
    pub id: i32,
    pub user_id: Uuid,

    pub name: String,
    pub description: Option<String>,
    pub price: f64,
    pub image_url: Option<String>,
    pub store_id: Uuid,
    pub store_name: String,
    pub view_count: i64,
    pub order_count: i64,
    pub trend_score: f64,
    pub is_available: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct SpotlightStore {
    pub id: Uuid,
    pub user_id: Uuid,
    pub name: String,
    pub description: Option<String>,
    pub image_url: Option<String>,
    pub rating: Option<f64>,
    pub review_count: i32,
    pub featured_products: Vec<RecommendationProduct>,
    pub special_offer: Option<String>,
    pub is_active: bool,
}

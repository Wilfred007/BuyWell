use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct UserProductLike {
    pub id: Uuid,
    pub user_id: Uuid,
    pub product_id: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct LikeProductRequest {
    pub product_id: i32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct LikeResponse {
    pub success: bool,
    pub liked: bool,
    pub message: String,
}

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct ProductWithLikeStatus {
    pub product_id: i32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_id: Option<String>,
    pub name: String,
    pub description: Option<String>,
    pub price: Option<String>,
    pub image_url: Option<String>,
    pub is_liked: bool,
    pub like_count: i64,
    pub store_name: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct LikedProductsResponse {
    pub products: Vec<ProductWithLikeStatus>,
    pub total_count: i64,
    pub page: i32,
    pub per_page: i32,
    pub total_pages: i32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ProductLikeStats {
    pub product_id: i32,
    pub total_likes: i64,
    pub recent_likes: i64, // likes in the last 24 hours
}

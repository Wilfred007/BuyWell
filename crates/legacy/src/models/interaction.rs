use bigdecimal::BigDecimal as Decimal;
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct UserStoreInteraction {
    pub id: Uuid,
    pub user_id: Uuid,
    pub store_id: Uuid,
    pub interaction_type: InteractionType,
    pub interaction_count: i32,
    pub interaction_value: Option<Decimal>,
    pub session_id: Option<String>,
    pub user_location: Option<String>, // Stored as text representation of POINT
    pub last_interaction: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct UserProductInteraction {
    pub id: Uuid,
    pub user_id: Uuid,
    pub product_id: i32,
    pub interaction_type: ProductInteractionType,
    pub interaction_count: i32,
    pub last_interaction: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct StorePerformanceMetrics {
    pub id: Uuid,
    pub store_id: Uuid,
    pub metric_date: NaiveDate,
    pub total_views: i32,
    pub unique_viewers: i32,
    pub total_searches: i32,
    pub conversion_rate: Decimal,
    pub avg_response_time_hours: Option<Decimal>,
    pub total_orders: i32,
    pub total_revenue: Decimal,
    pub avg_order_value: Decimal,
    pub avg_rating: Option<Decimal>,
    pub total_ratings: i32,
    pub return_customer_rate: Decimal,
    pub view_growth_rate: Decimal,
    pub order_growth_rate: Decimal,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct LabelPerformance {
    pub id: Uuid,
    pub store_id: Uuid,
    pub label_id: i32,
    pub views_since_assignment: i32,
    pub conversions_since_assignment: i32,
    pub revenue_since_assignment: Decimal,
    pub label_conversion_rate: Decimal,
    pub label_effectiveness_score: Decimal,
    pub assignment_date: DateTime<Utc>,
    pub last_performance_check: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, sqlx::Type, Clone)]
#[sqlx(type_name = "varchar", rename_all = "snake_case")]
pub enum InteractionType {
    StoreView,
    StoreSearch,
    ProductView,
    ProductSearch,
    CartAdd,
    Purchase,
    CallInitiated,
    StoreRated,
    StoreFollowed,
    Search,
    View,
    Browse,
}

#[derive(Debug, Serialize, Deserialize, sqlx::Type, Clone)]
#[sqlx(type_name = "varchar", rename_all = "snake_case")]
pub enum ProductInteractionType {
    View,
    CartAdd,
    Purchase,
    Search,
    Like,
    Unlike,
}

// Request/Response DTOs
#[derive(Debug, Serialize, Deserialize)]
pub struct TrackInteractionRequest {
    pub store_id: Option<Uuid>,
    pub product_id: Option<i32>,
    pub interaction_type: String,
    pub interaction_value: Option<Decimal>,
    pub session_id: Option<String>,
    pub user_location: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct StoreMetricsResponse {
    pub store_id: Uuid,
    pub total_views: i32,
    pub unique_viewers: i32,
    pub conversion_rate: f64,
    pub avg_response_time_hours: Option<f64>,
    pub avg_rating: Option<f64>,
    pub total_ratings: i32,
    pub view_growth_rate: f64,
    pub order_growth_rate: f64,
    pub days_since_creation: i32,
    pub total_orders: i32,
    pub return_customer_rate: f64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct LabelAssignmentResult {
    pub store_id: Uuid,
    pub labels_assigned: Vec<String>,
    pub labels_removed: Vec<String>,
    pub assignment_reason: String,
}

impl From<&str> for InteractionType {
    fn from(s: &str) -> Self {
        match s {
            "store_view" => InteractionType::StoreView,
            "store_search" => InteractionType::StoreSearch,
            "product_view" => InteractionType::ProductView,
            "product_search" => InteractionType::ProductSearch,
            "cart_add" => InteractionType::CartAdd,
            "purchase" => InteractionType::Purchase,
            "call_initiated" => InteractionType::CallInitiated,
            "store_rated" => InteractionType::StoreRated,
            "store_followed" => InteractionType::StoreFollowed,
            "search" => InteractionType::Search,
            "view" => InteractionType::View,
            "browse" => InteractionType::Browse,
            _ => InteractionType::StoreView, // Default fallback
        }
    }
}

impl From<&str> for ProductInteractionType {
    fn from(s: &str) -> Self {
        match s {
            "view" => ProductInteractionType::View,
            "cart_add" => ProductInteractionType::CartAdd,
            "purchase" => ProductInteractionType::Purchase,
            "search" => ProductInteractionType::Search,
            "like" => ProductInteractionType::Like,
            "unlike" => ProductInteractionType::Unlike,
            _ => ProductInteractionType::View, // Default fallback
        }
    }
}

impl ToString for InteractionType {
    fn to_string(&self) -> String {
        match self {
            InteractionType::StoreView => "store_view".to_string(),
            InteractionType::StoreSearch => "store_search".to_string(),
            InteractionType::ProductView => "product_view".to_string(),
            InteractionType::ProductSearch => "product_search".to_string(),
            InteractionType::CartAdd => "cart_add".to_string(),
            InteractionType::Purchase => "purchase".to_string(),
            InteractionType::CallInitiated => "call_initiated".to_string(),
            InteractionType::StoreRated => "store_rated".to_string(),
            InteractionType::StoreFollowed => "store_followed".to_string(),
            InteractionType::Search => "search".to_string(),
            InteractionType::View => "view".to_string(),
            InteractionType::Browse => "browse".to_string(),
        }
    }
}

impl ToString for ProductInteractionType {
    fn to_string(&self) -> String {
        match self {
            ProductInteractionType::View => "view".to_string(),
            ProductInteractionType::CartAdd => "cart_add".to_string(),
            ProductInteractionType::Purchase => "purchase".to_string(),
            ProductInteractionType::Search => "search".to_string(),
            ProductInteractionType::Like => "like".to_string(),
            ProductInteractionType::Unlike => "unlike".to_string(),
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AnalyticsSummary {
    pub revenue: f64,
    pub revenue_growth: f64,
    pub orders_completed: i64,
    pub orders_growth: f64,
    pub call_volume: i64,
    pub avg_rating: f64,
    pub response_time_mins: f64,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ChartPoint {
    pub label: String,
    pub value: f64,
    pub secondary_value: Option<f64>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct RatingDistribution {
    pub rating: i32,
    pub count: i64,
}

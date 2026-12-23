use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

/// Enum-like strings for order status.
/// Stored as VARCHAR(32) in the database.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum OrderStatus {
    PaymentConfirmed,
    Packaged,
    ServiceInProgress,
    ReadyForDelivery,
    Delivered,
    Cancelled,
}

impl OrderStatus {
    pub fn as_str(&self) -> &str {
        match self {
            OrderStatus::PaymentConfirmed => "payment_confirmed",
            OrderStatus::Packaged => "packaged",
            OrderStatus::ServiceInProgress => "service_in_progress",
            OrderStatus::ReadyForDelivery => "ready_for_delivery",
            OrderStatus::Delivered => "delivered",
            OrderStatus::Cancelled => "cancelled",
        }
    }
}

/// Per-store order stored in the `orders` table.
#[derive(Debug, Serialize, Deserialize, FromRow, Clone)]
pub struct Order {
    pub id: Uuid,
    pub checkout_id: Uuid,
    pub user_id: Uuid,
    pub store_id: Uuid,
    pub store_name: String,
    pub store_image: Option<String>,
    pub delivery_address: String,
    pub additional_notes: Option<String>,
    pub currency: String,
    pub total_amount: f64,
    pub status: String,
    pub paystack_reference: Option<String>,
    pub escrow_release_type: Option<String>, // "instant", "on_delivery", "custom_date"
    pub escrow_release_date: Option<DateTime<Utc>>, // for custom_date
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub paid_at: Option<DateTime<Utc>>,
}

/// Product line item for an order, stored in `order_items`.
#[derive(Debug, Serialize, Deserialize, FromRow, Clone)]
pub struct OrderItem {
    pub id: Uuid,
    pub order_id: Uuid,
    pub product_id: Option<i32>,
    pub product_name: String,
    pub price: f64,
    pub quantity: i32,
    pub line_total: f64,
    pub metadata: Option<serde_json::Value>,
    pub created_at: DateTime<Utc>,
}

/// Historical status entry for an order, stored in `order_status_history`.
#[derive(Debug, Serialize, Deserialize, FromRow, Clone)]
pub struct OrderStatusHistory {
    pub id: Uuid,
    pub order_id: Uuid,
    pub status: String,
    pub created_at: DateTime<Utc>,
}

/// Response model for user-facing order (one order per store).
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct UserOrderItemResponse {
    pub item_id: Option<i32>,
    pub item_type: String, // "product" or "service"
    pub item_name: String,
    pub price: f64,
    pub quantity: i32,
    pub line_total: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub item_image_url: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct OrderStatusHistoryEntry {
    pub status: String,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct UserOrderResponse {
    pub order_id: Uuid,
    pub checkout_id: Uuid,
    pub store_id: Uuid,
    pub store_name: String,
    pub store_image: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store_image_url: Option<String>, // Cloudflare URL for purchases
    #[serde(skip_serializing_if = "Option::is_none")]
    pub buyer_id: Option<Uuid>, // For sales endpoint
    #[serde(skip_serializing_if = "Option::is_none")]
    pub buyer_name: Option<String>, // For sales endpoint
    #[serde(skip_serializing_if = "Option::is_none")]
    pub buyer_profile_image_url: Option<String>, // Cloudflare URL for sales
    pub status: String,
    pub status_history: Vec<OrderStatusHistoryEntry>,
    pub currency: String,
    pub total_amount: f64,
    pub delivery_address: String,
    pub additional_notes: Option<String>,
    pub items: Vec<UserOrderItemResponse>,
    pub paystack_reference: Option<String>,
    pub created_at: DateTime<Utc>,
    pub paid_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct UserOrdersListResponse {
    pub orders: Vec<UserOrderResponse>,
}

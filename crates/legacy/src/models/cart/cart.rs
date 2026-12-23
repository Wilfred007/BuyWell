use bigdecimal::BigDecimal;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;
use validator::Validate;

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct Cart {
    pub id: i32,
    pub user_id: Uuid,
    pub store_id: Uuid,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct CartItem {
    pub id: i32,
    pub cart_id: i32,
    pub product_id: Option<i32>,
    pub service_id: Option<i32>,
    pub quantity: i32,
    pub price: BigDecimal,
    pub is_service: Option<bool>,
    pub awaiting_quote: Option<bool>,
    pub quoted_price: Option<BigDecimal>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize, Validate)]
pub struct AddToCartRequest {
    pub product_id: i32,
    #[validate(range(min = 1, max = 100, message = "Quantity must be between 1 and 100"))]
    pub quantity: i32,
}

#[derive(Debug, Serialize, Deserialize, Validate)]
pub struct AddServiceToCartRequest {
    pub service_id: i32,
    #[validate(range(min = 1, max = 100, message = "Quantity must be between 1 and 100"))]
    pub quantity: i32,
    pub package_id: Option<i32>,
}

#[derive(Debug, Serialize, Deserialize, Validate)]
pub struct UpdateCartItemRequest {
    #[validate(range(min = 1, max = 100, message = "Quantity must be between 1 and 100"))]
    pub quantity: i32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CartItemResponse {
    pub id: i32,
    pub product_id: Option<i32>,
    pub service_id: Option<i32>,
    pub product_name: Option<String>,
    pub service_name: Option<String>,
    pub product_image_id: Option<String>,
    pub quantity: i32,
    pub unit_price: BigDecimal,
    pub total_price: BigDecimal,
    pub store_id: Uuid,
    pub is_service: bool,
    pub awaiting_quote: bool,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CartResponse {
    pub id: i32,
    pub store_id: Uuid,
    pub store_name: String,
    pub items: Vec<CartItemResponse>,
    pub total_items: i32,
    pub total_amount: BigDecimal,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CartSummaryResponse {
    pub carts: Vec<CartResponse>,
    pub total_carts: i32,
    pub grand_total: BigDecimal,
}

// Service Quote Models
#[derive(Debug, Serialize, Deserialize, FromRow)]
pub struct ServiceQuote {
    pub id: i32,
    pub cart_item_id: i32,  // Renamed from item_id for client-side cart architecture
    pub service_id: i32,
    pub customer_id: Uuid,
    pub vendor_id: Uuid,
    pub store_id: Uuid,
    pub quoted_price: BigDecimal,
    pub final_price: BigDecimal,  // Alias for quoted_price (for API consistency)
    pub vendor_message: Option<String>,
    pub status: Option<String>,
    pub expires_at: Option<chrono::NaiveDateTime>,
    pub created_at: Option<chrono::NaiveDateTime>,
    pub updated_at: Option<chrono::NaiveDateTime>,
}

#[derive(Debug, Serialize, Deserialize, Validate)]
pub struct SetServiceQuoteRequest {
    pub item_id: i32,
    pub service_id: i32,
    #[validate(range(min = 0.0, message = "Price must be greater than or equal to 0"))]
    pub final_price: f64,
    pub customer_id: String,
    pub vendor_id: String,
    pub store_id: String,
    pub vendor_message: Option<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ServiceQuoteResponse {
    pub item_id: i32,
    pub service_id: i32,
    pub service_name: String,
    pub quoted_price: f64,
    pub vendor_message: Option<String>,
    pub status: String,
    pub expires_at: Option<String>,
    pub set_at: String,
}

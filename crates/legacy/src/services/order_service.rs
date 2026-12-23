use crate::errors::AppError;
use crate::models::order::order::Order;
use sqlx::{Postgres, Transaction};
use uuid::Uuid;

pub struct OrderService;

/// Data structure for creating an order from a product payment
#[derive(Debug, Clone)]
pub struct CreateOrderFromPaymentData {
    pub buyer_id: Uuid,
    pub store_id: Uuid,
    pub store_name: String,
    pub store_image: Option<String>,
    pub delivery_address: String,
    pub additional_notes: Option<String>,
    pub total_amount: f64,
    pub paystack_reference: Option<String>,
    pub items: Vec<OrderItemData>,
    pub escrow_release_type: Option<String>, // "instant", "on_delivery", "custom_date"
    pub escrow_release_date: Option<chrono::DateTime<chrono::Utc>>, // for custom_date
}

#[derive(Debug, Clone)]
pub struct OrderItemData {
    pub product_id: Option<i32>,  // Changed to Option - can be null for services
    pub service_id: Option<i32>,  // Added for services
    pub product_name: String,
    pub price: f64,
    pub quantity: i32,
    pub line_total: f64,
    pub item_type: String, // "main", "complimentary", or "extra"
}

/// Data structure for creating multiple orders from a multi-store payment
#[derive(Debug, Clone)]
pub struct CreateMultiStoreOrdersData {
    pub checkout_id: Uuid,
    pub buyer_id: Uuid,
    pub delivery_address: String,
    pub additional_notes: Option<String>,
    pub paystack_reference: Option<String>,
    pub stores: Vec<MultiStoreOrderData>,
}

#[derive(Debug, Clone)]
pub struct MultiStoreOrderData {
    pub store_id: Uuid,
    pub store_name: String,
    pub store_image: Option<String>,
    pub store_total_amount: f64,
    pub items: Vec<OrderItemData>,
    pub escrow_release_type: Option<String>, // "instant", "on_delivery", "custom_date"
    pub escrow_release_date: Option<chrono::DateTime<chrono::Utc>>, // for custom_date
}

impl OrderService {
    /// Create an order from a product payment with batch inserts for scalability
    /// This method creates:
    /// 1. Order record
    /// 2. All order_items in a single batch insert
    /// 3. Order status history entry
    /// All within a single transaction for atomicity
    pub async fn create_order_from_payment(
        tx: &mut Transaction<'_, Postgres>,
        data: CreateOrderFromPaymentData,
    ) -> Result<Order, AppError> {
        // Generate checkout_id and order_id
        let checkout_id = Uuid::new_v4();
        let order_id = Uuid::new_v4();

        // Determine escrow release type (default to "instant")
        let escrow_release_type = data.escrow_release_type.as_deref().unwrap_or("instant");

        // Create order record
        let order = sqlx::query_as!(
            Order,
            r#"
            INSERT INTO orders (
                id,
                checkout_id,
                user_id,
                store_id,
                store_name,
                store_image,
                delivery_address,
                additional_notes,
                currency,
                total_amount,
                status,
                paystack_reference,
                escrow_release_type,
                escrow_release_date,
                paid_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, NOW())
            RETURNING id, checkout_id, user_id, store_id, store_name, store_image,
                      delivery_address, additional_notes, currency, total_amount,
                      status, paystack_reference, escrow_release_type, escrow_release_date,
                      created_at, updated_at, paid_at
            "#,
            order_id,
            checkout_id,
            data.buyer_id,
            data.store_id,
            data.store_name,
            data.store_image,
            data.delivery_address,
            data.additional_notes,
            "NGN", // currency
            data.total_amount,
            "payment_confirmed", // status
            data.paystack_reference,
            escrow_release_type,
            data.escrow_release_date
        )
        .fetch_one(&mut **tx)
        .await
        .map_err(|e| AppError::InternalServerError(format!("Failed to create order: {}", e)))?;

        // Insert all order items (efficient for small batches, all within transaction)
        for item in &data.items {
            let metadata = serde_json::json!({
                "type": item.item_type
            });

            sqlx::query!(
                r#"
                INSERT INTO order_items (
                    order_id,
                    product_id,
                    service_id,
                    product_name,
                    price,
                    quantity,
                    line_total,
                    metadata
                )
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
                "#,
                order_id,
                item.product_id,
                item.service_id,
                item.product_name,
                item.price,
                item.quantity,
                item.line_total,
                metadata
            )
            .execute(&mut **tx)
            .await
            .map_err(|e| {
                AppError::InternalServerError(format!("Failed to insert order item: {}", e))
            })?;
        }

        // Create order status history entry
        sqlx::query!(
            r#"
            INSERT INTO order_status_history (order_id, status)
            VALUES ($1, $2)
            "#,
            order_id,
            "payment_confirmed"
        )
        .execute(&mut **tx)
        .await
        .map_err(|e| {
            AppError::InternalServerError(format!("Failed to create order status history: {}", e))
        })?;

        Ok(order)
    }

    /// Create multiple orders from a multi-store payment (optimized for batch operations)
    /// This method creates:
    /// 1. One order per store
    /// 2. All order_items for all stores
    /// 3. Order status history entries for all orders
    /// All within a single transaction for atomicity
    pub async fn create_multi_store_orders_from_payment(
        tx: &mut Transaction<'_, Postgres>,
        data: CreateMultiStoreOrdersData,
    ) -> Result<Vec<Order>, AppError> {
        let mut orders = Vec::new();

        // Create one order per store
        for store_data in &data.stores {
            let order_id = Uuid::new_v4();

            let order = sqlx::query_as!(
                Order,
                r#"
                INSERT INTO orders (
                    id,
                    checkout_id,
                    user_id,
                    store_id,
                    store_name,
                    store_image,
                    delivery_address,
                    additional_notes,
                    currency,
                    total_amount,
                    status,
                    paystack_reference,
                    escrow_release_type,
                    escrow_release_date,
                    paid_at
                )
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, NOW())
                RETURNING id, checkout_id, user_id, store_id, store_name, store_image,
                          delivery_address, additional_notes, currency, total_amount,
                          status, paystack_reference, escrow_release_type, escrow_release_date,
                          created_at, updated_at, paid_at
                "#,
                order_id,
                data.checkout_id,
                data.buyer_id,
                store_data.store_id,
                store_data.store_name,
                store_data.store_image,
                data.delivery_address,
                data.additional_notes,
                "NGN", // currency
                store_data.store_total_amount,
                "payment_confirmed", // status
                data.paystack_reference,
                store_data
                    .escrow_release_type
                    .as_deref()
                    .unwrap_or("instant"),
                store_data.escrow_release_date
            )
            .fetch_one(&mut **tx)
            .await
            .map_err(|e| {
                AppError::InternalServerError(format!(
                    "Failed to create order for store {}: {}",
                    store_data.store_id, e
                ))
            })?;

            // Insert all order items for this store
            for item in &store_data.items {
                let metadata = serde_json::json!({
                    "type": item.item_type
                });

                sqlx::query!(
                    r#"
                    INSERT INTO order_items (
                        order_id,
                        product_id,
                        service_id,
                        product_name,
                        price,
                        quantity,
                        line_total,
                        metadata
                    )
                    VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
                    "#,
                    order_id,
                    item.product_id,
                    item.service_id,
                    item.product_name,
                    item.price,
                    item.quantity,
                    item.line_total,
                    metadata
                )
                .execute(&mut **tx)
                .await
                .map_err(|e| {
                    AppError::InternalServerError(format!("Failed to insert order item: {}", e))
                })?;
            }

            // Create order status history entry
            sqlx::query!(
                r#"
                INSERT INTO order_status_history (order_id, status)
                VALUES ($1, $2)
                "#,
                order_id,
                "payment_confirmed"
            )
            .execute(&mut **tx)
            .await
            .map_err(|e| {
                AppError::InternalServerError(format!(
                    "Failed to create order status history: {}",
                    e
                ))
            })?;

            orders.push(order);
        }

        Ok(orders)
    }
}

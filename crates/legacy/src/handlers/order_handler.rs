use crate::handlers::ws_handler::{send_chat_message_notification, UserConnMap, WsOutgoingMessage};
use crate::middleware::auth::{extract_store_id, AuthenticatedUser};
use crate::models::order::order::{
    Order, OrderStatusHistory, OrderStatusHistoryEntry, UserOrderItemResponse, UserOrderResponse,
    UserOrdersListResponse,
};
use crate::models::response::ApiResponse;
use crate::services::escrow_service::EscrowService;
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse, Responder};
use chrono::{DateTime, Utc};
use sqlx::{PgPool, Row};
use std::collections::HashMap;
use uuid::Uuid;

/// Get orders for the authenticated user.
/// NOTE: This assumes you have middleware to inject the authenticated user_id into extensions.
pub async fn get_user_orders(pool: web::Data<PgPool>, req: HttpRequest) -> impl Responder {
    // Extract authenticated user from request extensions (set by Authentication middleware).
    let extensions = req.extensions();
    let authenticated_user = match extensions.get::<AuthenticatedUser>() {
        Some(user) => user,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("Authentication required"));
        }
    };
    let user_id = authenticated_user.user_id;

    let orders: Vec<Order> = match sqlx::query_as!(
        Order,
        r#"
        SELECT o.id, o.checkout_id, o.user_id, o.store_id, o.store_name, 
               COALESCE(s.logo_image_id, o.store_image) as "store_image",
               o.delivery_address, o.additional_notes, o.currency, o.total_amount,
               o.status, o.paystack_reference, o.escrow_release_type, o.escrow_release_date,
               o.created_at, o.updated_at, o.paid_at
        FROM orders o
        LEFT JOIN stores s ON o.store_id = s.id
        WHERE o.user_id = $1
        ORDER BY o.created_at DESC
        "#,
        user_id
    )
    .fetch_all(&**pool)
    .await
    {
        Ok(list) => list,
        Err(e) => {
            eprintln!("Error fetching user orders: {e}");
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Failed to fetch orders"));
        }
    };

    if orders.is_empty() {
        return HttpResponse::Ok().json(ApiResponse::success(
            UserOrdersListResponse { orders: Vec::new() },
            "Orders fetched successfully",
        ));
    }

    // Load all order_ids
    let order_ids: Vec<Uuid> = orders.iter().map(|o| o.id).collect();

    // Fetch items for all orders
    let order_items = match sqlx::query!(
        r#"
        SELECT oi.id, oi.order_id, oi.product_id, oi.service_id, oi.product_name, oi.price, oi.quantity,
               oi.line_total, oi.metadata, oi.created_at,
               (SELECT pi.image_id FROM product_images pi WHERE pi.product_id = oi.product_id ORDER BY display_order ASC LIMIT 1) as "product_image_id?",
               (SELECT si.image_id FROM service_images si WHERE si.service_id = oi.service_id ORDER BY image_order ASC LIMIT 1) as "service_image_id?"
        FROM order_items oi
        WHERE oi.order_id = ANY($1)
        "#,
        &order_ids
    )
    .fetch_all(&**pool)
    .await
    {
        Ok(list) => list,
        Err(e) => {
            eprintln!("Error fetching order items: {e}");
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Failed to fetch order items"));
        }
    };

    // Fetch status history for all orders
    let status_history_rows: Vec<OrderStatusHistory> = match sqlx::query_as!(
        OrderStatusHistory,
        r#"
        SELECT id, order_id, status, created_at
        FROM order_status_history
        WHERE order_id = ANY($1)
        ORDER BY created_at ASC
        "#,
        &order_ids
    )
    .fetch_all(&**pool)
    .await
    {
        Ok(list) => list,
        Err(e) => {
            eprintln!("Error fetching order status history: {e}");
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error(
                "Failed to fetch order status history",
            ));
        }
    };

    let mut items_by_order: HashMap<Uuid, Vec<UserOrderItemResponse>> = HashMap::new();

    // Initialize Cloudflare service for image URL conversion
    use crate::config::Config;
    use crate::services::cloudflare_service::CloudflareService;
    let config = match req.app_data::<web::Data<Config>>() {
        Some(cfg) => cfg.get_ref().clone(),
        None => return HttpResponse::InternalServerError().json(ApiResponse::<()>::error("Missing app config")),
    };
    let cloudflare_service = CloudflareService::new(config);

    for item in order_items {
        // Determine item type and get appropriate image
        let (item_id, item_type, item_image_url) = if let Some(product_id) = item.product_id {
            // It's a product
            let product_image_url = item.product_image_id
                .as_ref()
                .filter(|id| !id.is_empty())
                .map(|id| cloudflare_service.get_image_url(id));
            (Some(product_id), "product".to_string(), product_image_url)
        } else if let Some(service_id) = item.service_id {
            // It's a service
            let service_image_url = item.service_image_id
                .as_ref()
                .filter(|id| !id.is_empty())
                .map(|id| cloudflare_service.get_image_url(id));
            (Some(service_id), "service".to_string(), service_image_url)
        } else {
            // Neither product nor service (shouldn't happen, but handle gracefully)
            (None, "unknown".to_string(), None)
        };

        items_by_order
            .entry(item.order_id)
            .or_default()
            .push(UserOrderItemResponse {
                item_id,
                item_type,
                item_name: item.product_name,
                price: item.price,
                quantity: item.quantity,
                line_total: item.line_total,
                item_image_url,
            });
    }

    let mut history_by_order: HashMap<Uuid, Vec<OrderStatusHistoryEntry>> = HashMap::new();
    for h in status_history_rows {
        history_by_order
            .entry(h.order_id)
            .or_default()
            .push(OrderStatusHistoryEntry {
                status: h.status,
                timestamp: h.created_at,
            });
    }

    let responses: Vec<UserOrderResponse> = orders
        .into_iter()
        .map(|o| {
            // Convert store image ID to Cloudflare URL
            // Filter out NULL and empty strings
            let store_image_url = o
                .store_image
                .as_ref()
                .filter(|id| !id.is_empty())
                .map(|image_id| cloudflare_service.get_image_url(image_id));

            UserOrderResponse {
                order_id: o.id,
                checkout_id: o.checkout_id,
                store_id: o.store_id,
                store_name: o.store_name,
                store_image: o.store_image,
                store_image_url, // Cloudflare URL
                buyer_id: None,  // Not shown in purchases
                buyer_name: None,
                buyer_profile_image_url: None,
                status: o.status,
                status_history: history_by_order.remove(&o.id).unwrap_or_else(Vec::new),
                currency: o.currency,
                total_amount: o.total_amount,
                delivery_address: o.delivery_address,
                additional_notes: o.additional_notes,
                items: items_by_order.remove(&o.id).unwrap_or_else(Vec::new),
                paystack_reference: o.paystack_reference,
                created_at: o.created_at,
                paid_at: o.paid_at,
            }
        })
        .collect();

    HttpResponse::Ok().json(ApiResponse::success(
        UserOrdersListResponse { orders: responses },
        "Orders fetched successfully",
    ))
}

/// Get sales (orders) for the authenticated store owner.
pub async fn get_store_sales(pool: web::Data<PgPool>, req: HttpRequest) -> impl Responder {
    // Resolve the store_id for the current authenticated user
    let store_id = match extract_store_id(&req, &pool).await {
        Ok(id) => id,
        Err(e) => {
            eprintln!("Failed to extract store_id for sales: {}", e);
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("Store authentication required"));
        }
    };

    let orders: Vec<Order> = match sqlx::query_as!(
        Order,
        r#"
        SELECT o.id, o.checkout_id, o.user_id, o.store_id, o.store_name, 
               COALESCE(s.logo_image_id, o.store_image) as "store_image",
               o.delivery_address, o.additional_notes, o.currency, o.total_amount,
               o.status, o.paystack_reference, o.escrow_release_type, o.escrow_release_date,
               o.created_at, o.updated_at, o.paid_at
        FROM orders o
        LEFT JOIN stores s ON o.store_id = s.id
        WHERE o.store_id = $1
        ORDER BY o.created_at DESC
        "#,
        store_id
    )
    .fetch_all(&**pool)
    .await
    {
        Ok(list) => list,
        Err(e) => {
            eprintln!("Error fetching store sales: {e}");
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Failed to fetch sales"));
        }
    };

    if orders.is_empty() {
        return HttpResponse::Ok().json(ApiResponse::success(
            UserOrdersListResponse { orders: Vec::new() },
            "Sales fetched successfully",
        ));
    }

    let order_ids: Vec<Uuid> = orders.iter().map(|o| o.id).collect();

    let order_items = match sqlx::query!(
        r#"
        SELECT oi.id, oi.order_id, oi.product_id, oi.service_id, oi.product_name, oi.price, oi.quantity,
               oi.line_total, oi.metadata, oi.created_at,
               (SELECT pi.image_id FROM product_images pi WHERE pi.product_id = oi.product_id ORDER BY display_order ASC LIMIT 1) as "product_image_id?",
               (SELECT si.image_id FROM service_images si WHERE si.service_id = oi.service_id ORDER BY image_order ASC LIMIT 1) as "service_image_id?"
        FROM order_items oi
        WHERE oi.order_id = ANY($1)
        "#,
        &order_ids
    )
    .fetch_all(&**pool)
    .await
    {
        Ok(list) => list,
        Err(e) => {
            eprintln!("Error fetching order items for sales: {e}");
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Failed to fetch sales items"));
        }
    };

    let status_history_rows: Vec<OrderStatusHistory> = match sqlx::query_as!(
        OrderStatusHistory,
        r#"
        SELECT id, order_id, status, created_at
        FROM order_status_history
        WHERE order_id = ANY($1)
        ORDER BY created_at ASC
        "#,
        &order_ids
    )
    .fetch_all(&**pool)
    .await
    {
        Ok(list) => list,
        Err(e) => {
            eprintln!("Error fetching order status history for sales: {e}");
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error(
                "Failed to fetch sales status history",
            ));
        }
    };

    let mut items_by_order: HashMap<Uuid, Vec<UserOrderItemResponse>> = HashMap::new();

    // Initialize Cloudflare service for image URL conversion
    use crate::config::Config;
    use crate::services::cloudflare_service::CloudflareService;
    let config = match req.app_data::<web::Data<Config>>() {
        Some(cfg) => cfg.get_ref().clone(),
        None => return HttpResponse::InternalServerError().json(ApiResponse::<()>::error("Missing app config")),
    };
    let cloudflare_service = CloudflareService::new(config);

    for item in order_items {
        // Determine item type and get appropriate image
        let (item_id, item_type, item_image_url) = if let Some(product_id) = item.product_id {
            // It's a product
            let product_image_url = item.product_image_id
                .as_ref()
                .filter(|id| !id.is_empty())
                .map(|id| cloudflare_service.get_image_url(id));
            (Some(product_id), "product".to_string(), product_image_url)
        } else if let Some(service_id) = item.service_id {
            // It's a service
            let service_image_url = item.service_image_id
                .as_ref()
                .filter(|id| !id.is_empty())
                .map(|id| cloudflare_service.get_image_url(id));
            (Some(service_id), "service".to_string(), service_image_url)
        } else {
            // Neither product nor service (shouldn't happen, but handle gracefully)
            (None, "unknown".to_string(), None)
        };

        items_by_order
            .entry(item.order_id)
            .or_default()
            .push(UserOrderItemResponse {
                item_id,
                item_type,
                item_name: item.product_name,
                price: item.price,
                quantity: item.quantity,
                line_total: item.line_total,
                item_image_url,
            });
    }

    let mut history_by_order: HashMap<Uuid, Vec<OrderStatusHistoryEntry>> = HashMap::new();
    for h in status_history_rows {
        history_by_order
            .entry(h.order_id)
            .or_default()
            .push(OrderStatusHistoryEntry {
                status: h.status,
                timestamp: h.created_at,
            });
    }

    // Fetch buyer information for all orders
    let buyer_ids: Vec<Uuid> = orders.iter().map(|o| o.user_id).collect();

    let buyer_info_rows = match sqlx::query!(
        r#"
        SELECT id, first_name, last_name, profile_image_id
        FROM users
        WHERE id = ANY($1)
        "#,
        &buyer_ids
    )
    .fetch_all(&**pool)
    .await
    {
        Ok(rows) => rows,
        Err(e) => {
            eprintln!("Error fetching buyer info for sales: {e}");
            return HttpResponse::InternalServerError().json(ApiResponse::<()>::error(
                "Failed to fetch buyer information",
            ));
        }
    };

    // Build map of buyer_id -> (name, profile_image_id)
    let mut buyer_info_map: HashMap<Uuid, (String, Option<String>)> = HashMap::new();
    for row in buyer_info_rows {
        let full_name = match (&row.first_name, &row.last_name) {
            (Some(first), Some(last)) => format!("{} {}", first, last),
            (Some(first), None) => first.clone(),
            (None, Some(last)) => last.clone(),
            (None, None) => "Unknown User".to_string(),
        };
        buyer_info_map.insert(row.id, (full_name, row.profile_image_id));
    }

    let responses: Vec<UserOrderResponse> = orders
        .into_iter()
        .map(|o| {
            // Get buyer info
            let (buyer_name, buyer_profile_image_url) = buyer_info_map
                .get(&o.user_id)
                .map(|(name, image_id)| {
                    let url = image_id
                        .as_ref()
                        .filter(|id| !id.is_empty())
                        .map(|id| cloudflare_service.get_image_url(id));
                    (Some(name.clone()), url)
                })
                .unwrap_or((None, None));

            // Convert store image ID to Cloudflare URL
            // Filter out NULL and empty strings
            let store_image_url = o
                .store_image
                .as_ref()
                .filter(|id| !id.is_empty())
                .map(|image_id| cloudflare_service.get_image_url(image_id));

            UserOrderResponse {
                order_id: o.id,
                checkout_id: o.checkout_id,
                store_id: o.store_id,
                store_name: o.store_name,
                store_image: o.store_image,
                store_image_url,           // Cloudflare URL
                buyer_id: Some(o.user_id), // Show buyer info in sales
                buyer_name,
                buyer_profile_image_url,
                status: o.status,
                status_history: history_by_order.remove(&o.id).unwrap_or_else(Vec::new),
                currency: o.currency,
                total_amount: o.total_amount,
                delivery_address: o.delivery_address,
                additional_notes: o.additional_notes,
                items: items_by_order.remove(&o.id).unwrap_or_else(Vec::new),
                paystack_reference: o.paystack_reference,
                created_at: o.created_at,
                paid_at: o.paid_at,
            }
        })
        .collect();

    HttpResponse::Ok().json(ApiResponse::success(
        UserOrdersListResponse { orders: responses },
        "Sales fetched successfully",
    ))
}

#[derive(serde::Deserialize)]
pub struct UpdateOrderStatusRequest {
    pub status: String, // "packaged", "service_in_progress", "ready_for_delivery", "delivered", "cancelled"
}

/// Update order status (for store owners)
/// When status is changed to "delivered", escrow with release_type "on_delivery" will be automatically released
pub async fn update_order_status(
    pool: web::Data<PgPool>,
    order_id: web::Path<Uuid>,
    req: web::Json<UpdateOrderStatusRequest>,
    http_req: HttpRequest,
    wallet_event_service: web::Data<
        std::sync::Arc<crate::services::wallet_event_service::WalletEventService>,
    >,
) -> impl Responder {
    // Validate status
    let valid_statuses = [
        "packaged",
        "service_in_progress",
        "ready_for_delivery",
        "delivered",
        "cancelled",
    ];
    if !valid_statuses.contains(&req.status.as_str()) {
        return HttpResponse::BadRequest().json(ApiResponse::<()>::error(
            "Invalid status. Must be one of: packaged, service_in_progress, ready_for_delivery, delivered, cancelled"
        ));
    }

    // Extract authenticated user and verify store ownership
    let extensions = http_req.extensions();
    let authenticated_user = match extensions.get::<AuthenticatedUser>() {
        Some(user) => user,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("Authentication required"));
        }
    };

    // Verify the order belongs to a store owned by the authenticated user
    let store_id = match extract_store_id(&http_req, &pool).await {
        Ok(id) => id,
        Err(_) => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("Store authentication required"));
        }
    };

    let order_id = *order_id;

    // Verify order belongs to this store
    let order_store_id_result: Result<Option<Uuid>, sqlx::Error> =
        sqlx::query_scalar("SELECT store_id FROM orders WHERE id = $1")
            .bind(order_id)
            .fetch_optional(&**pool)
            .await;

    match order_store_id_result {
        Ok(Some(order_store_id)) => {
            if order_store_id != store_id {
                return HttpResponse::Forbidden().json(ApiResponse::<()>::error(
                    "Order does not belong to your store",
                ));
            }
        }
        Ok(None) => {
            return HttpResponse::NotFound().json(ApiResponse::<()>::error("Order not found"));
        }
        Err(e) => {
            eprintln!("Error checking order: {e}");
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Database error"));
        }
    }

    // Start transaction
    let mut tx = match pool.begin().await {
        Ok(tx) => tx,
        Err(e) => {
            eprintln!("Failed to start transaction: {e}");
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Database error"));
        }
    };

    // Update order status
    let update_result = sqlx::query!(
        r#"
        UPDATE orders
        SET status = $1, updated_at = NOW()
        WHERE id = $2
        RETURNING id, status
        "#,
        req.status,
        order_id
    )
    .fetch_optional(&mut *tx)
    .await;

    if let Err(e) = update_result {
        eprintln!("Error updating order status: {e}");
        let _ = tx.rollback().await;
        return HttpResponse::InternalServerError()
            .json(ApiResponse::<()>::error("Failed to update order status"));
    }

    // Add status history entry
    if let Err(e) = sqlx::query!(
        r#"
        INSERT INTO order_status_history (order_id, status)
        VALUES ($1, $2)
        "#,
        order_id,
        req.status
    )
    .execute(&mut *tx)
    .await
    {
        eprintln!("Error adding status history: {e}");
        let _ = tx.rollback().await;
        return HttpResponse::InternalServerError()
            .json(ApiResponse::<()>::error("Failed to add status history"));
    }

    // If status is "delivered", check for and release escrow with release_type "on_delivery"
    if req.status == "delivered" {
        // Get escrow for this order
        let escrow_result =
            EscrowService::get_pending_on_delivery_escrows_by_order(&**pool, order_id).await;

        if let Ok(Some(escrow)) = escrow_result {
            // Release the escrow
            let release_result = EscrowService::release_escrow(&mut tx, escrow.id).await;
            match release_result {
                Ok((released_escrow, new_balance)) => {
                    // Send WebSocket notification to seller about escrow release
                    wallet_event_service
                        .broadcast_escrow_released(
                            &escrow.seller_id.to_string(),
                            &escrow.order_id.to_string(),
                            &escrow.id.to_string(),
                            escrow.amount,
                            new_balance,
                        )
                        .await;
                }
                Err(e) => {
                    eprintln!("Error releasing escrow on delivery: {e}");
                    let _ = tx.rollback().await;
                    return HttpResponse::InternalServerError().json(ApiResponse::<()>::error(
                        "Order status updated but failed to release escrow. Please contact support.",
                    ));
                }
            }
        }
    }

    // Commit transaction
    if let Err(e) = tx.commit().await {
        eprintln!("Error committing transaction: {e}");
        return HttpResponse::InternalServerError()
            .json(ApiResponse::<()>::error("Failed to commit transaction"));
    }

    // Broadcast the status change to everyone with access to this order:
    // the buyer, the seller (the authenticated store owner), and anyone
    // granted access via `shared_order_access`.
    let buyer_id: Option<Uuid> = sqlx::query_scalar("SELECT user_id FROM orders WHERE id = $1")
        .bind(order_id)
        .fetch_optional(&**pool)
        .await
        .ok()
        .flatten();

    let shared_user_ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT user_id FROM shared_order_access WHERE order_id = $1",
    )
    .bind(order_id)
    .fetch_all(&**pool)
    .await
    .unwrap_or_default();

    let mut recipient_ids: Vec<String> = vec![authenticated_user.user_id.to_string()];
    if let Some(buyer) = buyer_id {
        recipient_ids.push(buyer.to_string());
    }
    recipient_ids.extend(shared_user_ids.iter().map(|id| id.to_string()));

    wallet_event_service
        .broadcast_order_status_updated(&recipient_ids, &order_id.to_string(), &req.status)
        .await;

    HttpResponse::Ok().json(ApiResponse::<()>::message_only(
        "Order status updated successfully",
    ))
}

// ─────────────────────────────────────────────────────────────────────────
// Order sharing: grant read-only access to an order to other contacts via
// chat, with field-masked detail views per access level.
// ─────────────────────────────────────────────────────────────────────────

/// Result of checking whether a user may view a given order.
enum OrderAccessResult {
    NotFound,
    /// The buyer or the store owner — always has full access.
    Owner,
    /// A user granted access via `shared_order_access`, at the given level.
    Shared(String),
    /// Authenticated, but neither the owner nor in `shared_order_access`.
    Forbidden,
}

/// Resolve whether `user_id` may view `order_id`, and at what level.
async fn resolve_order_access(
    pool: &PgPool,
    order_id: Uuid,
    user_id: Uuid,
) -> Result<OrderAccessResult, sqlx::Error> {
    let order_row = sqlx::query("SELECT user_id, store_id FROM orders WHERE id = $1")
        .bind(order_id)
        .fetch_optional(pool)
        .await?;

    let Some(order_row) = order_row else {
        return Ok(OrderAccessResult::NotFound);
    };

    let buyer_id: Uuid = order_row.get("user_id");
    let store_id: Uuid = order_row.get("store_id");

    if buyer_id == user_id {
        return Ok(OrderAccessResult::Owner);
    }

    let is_seller: bool = sqlx::query_scalar(
        "SELECT EXISTS(SELECT 1 FROM stores WHERE id = $1 AND owner_id = $2)",
    )
    .bind(store_id)
    .bind(user_id)
    .fetch_one(pool)
    .await?;

    if is_seller {
        return Ok(OrderAccessResult::Owner);
    }

    let shared_level: Option<String> = sqlx::query_scalar(
        "SELECT access_level FROM shared_order_access WHERE order_id = $1 AND user_id = $2",
    )
    .bind(order_id)
    .bind(user_id)
    .fetch_optional(pool)
    .await?;

    Ok(shared_level.map_or(OrderAccessResult::Forbidden, OrderAccessResult::Shared))
}

fn order_status_label(status: &str) -> String {
    match status {
        "payment_confirmed" => "Payment confirmed",
        "packaged" => "Packaged and out for delivery",
        "service_in_progress" => "Service in progress",
        "ready_for_delivery" => "Ready for delivery",
        "delivered" => "Delivered",
        "cancelled" => "Cancelled",
        other => other,
    }
    .to_string()
}

fn full_name(first: Option<String>, last: Option<String>) -> String {
    match (first, last) {
        (Some(f), Some(l)) => format!("{} {}", f, l),
        (Some(f), None) => f,
        (None, Some(l)) => l,
        (None, None) => "Unknown".to_string(),
    }
}

#[derive(Debug, serde::Serialize)]
pub struct OrderParticipant {
    pub user_id: Uuid,
    pub name: String,
    pub role: String, // "buyer" | "vendor" | "shared"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub profile_image_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store_image_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub access_level: Option<String>,
}

#[derive(Debug, serde::Serialize)]
pub struct DeliveryTrackingStep {
    pub status: String,
    pub label: String,
    pub completed: bool,
    pub timestamp: DateTime<Utc>,
}

#[derive(Debug, serde::Serialize)]
pub struct OrderContact {
    pub id: Uuid,
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub phone: Option<String>,
}

#[derive(Debug, serde::Serialize)]
pub struct SharedOrderDetailResponse {
    pub id: Uuid,
    pub order_number: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub store_image_url: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_price: Option<f64>,
    pub created_at: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub paid_at: Option<DateTime<Utc>>,
    pub my_access_level: String,
    pub participants: Vec<OrderParticipant>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub items: Option<Vec<UserOrderItemResponse>>,
    pub delivery_address: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub delivery_tracking: Option<Vec<DeliveryTrackingStep>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub additional_notes: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub buyer: Option<OrderContact>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seller: Option<OrderContact>,
}

/// Fetch a single order, masking fields per the requester's access level.
///
/// `view_only`: items/prices/address/status, no tracking timeline, no contacts.
/// `updates_only`: delivery tracking + address + dates only — no items/prices.
/// `full_access` / owner: everything, same shape as the buyer's own order view.
pub async fn get_order_by_id(
    pool: web::Data<PgPool>,
    order_id: web::Path<Uuid>,
    http_req: HttpRequest,
) -> impl Responder {
    let extensions = http_req.extensions();
    let authenticated_user = match extensions.get::<AuthenticatedUser>() {
        Some(user) => user,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("Authentication required"));
        }
    };
    let user_id = authenticated_user.user_id;
    let order_id = *order_id;

    let access = match resolve_order_access(&pool, order_id, user_id).await {
        Ok(access) => access,
        Err(e) => {
            eprintln!("Error resolving order access: {e}");
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Database error"));
        }
    };

    let my_access_level = match &access {
        OrderAccessResult::NotFound => {
            return HttpResponse::NotFound().json(ApiResponse::<()>::error("Order not found"));
        }
        OrderAccessResult::Forbidden => {
            return HttpResponse::Forbidden()
                .json(ApiResponse::<()>::error("You do not have access to this order"));
        }
        OrderAccessResult::Owner => "owner".to_string(),
        OrderAccessResult::Shared(level) => level.clone(),
    };

    let order: Order = match sqlx::query_as::<_, Order>(
        r#"
        SELECT o.id, o.checkout_id, o.user_id, o.store_id, o.store_name,
               COALESCE(s.logo_image_id, o.store_image) as store_image,
               o.delivery_address, o.additional_notes, o.currency, o.total_amount,
               o.status, o.paystack_reference, o.escrow_release_type, o.escrow_release_date,
               o.created_at, o.updated_at, o.paid_at
        FROM orders o
        LEFT JOIN stores s ON s.id = o.store_id
        WHERE o.id = $1
        "#,
    )
    .bind(order_id)
    .fetch_one(&**pool)
    .await
    {
        Ok(o) => o,
        Err(e) => {
            eprintln!("Error fetching order: {e}");
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Failed to fetch order"));
        }
    };

    let show_full = my_access_level == "owner" || my_access_level == "full_access";
    let show_tracking = show_full || my_access_level == "updates_only";

    use crate::config::Config;
    use crate::services::cloudflare_service::CloudflareService;
    let config = match http_req.app_data::<web::Data<Config>>() {
        Some(cfg) => cfg.get_ref().clone(),
        None => {
            return HttpResponse::InternalServerError()
                .json(ApiResponse::<()>::error("Missing app config"));
        }
    };
    let cloudflare_service = CloudflareService::new(config);

    let store_image_url = order
        .store_image
        .as_ref()
        .filter(|id| !id.is_empty())
        .map(|id| cloudflare_service.get_image_url(id));

    // Items — only for view_only and full/owner (never for updates_only).
    let items = if my_access_level == "view_only" || show_full {
        match sqlx::query(
            r#"
            SELECT oi.product_id, oi.service_id, oi.product_name,
                   oi.price, oi.quantity, oi.line_total,
                   (SELECT pi.image_id FROM product_images pi
                    WHERE pi.product_id = oi.product_id
                    ORDER BY display_order ASC LIMIT 1) as product_image_id,
                   (SELECT si.image_id FROM service_images si
                    WHERE si.service_id = oi.service_id
                    ORDER BY image_order ASC LIMIT 1) as service_image_id
            FROM order_items oi
            WHERE oi.order_id = $1
            "#,
        )
        .bind(order_id)
        .fetch_all(&**pool)
        .await
        {
            Ok(rows) => Some(
                rows.into_iter()
                    .map(|row| {
                        let product_id: Option<i32> = row.get("product_id");
                        let service_id: Option<i32> = row.get("service_id");
                        let product_image_id: Option<String> =
                            row.try_get("product_image_id").ok().flatten();
                        let service_image_id: Option<String> =
                            row.try_get("service_image_id").ok().flatten();

                        let (item_id, item_type, item_image_url) = if let Some(pid) = product_id {
                            let url = product_image_id
                                .as_deref()
                                .filter(|id| !id.is_empty())
                                .map(|id| cloudflare_service.get_image_url(id));
                            (Some(pid), "product".to_string(), url)
                        } else if let Some(sid) = service_id {
                            let url = service_image_id
                                .as_deref()
                                .filter(|id| !id.is_empty())
                                .map(|id| cloudflare_service.get_image_url(id));
                            (Some(sid), "service".to_string(), url)
                        } else {
                            (None, "unknown".to_string(), None)
                        };

                        UserOrderItemResponse {
                            item_id,
                            item_type,
                            item_name: row.get("product_name"),
                            price: row.get("price"),
                            quantity: row.get("quantity"),
                            line_total: row.get("line_total"),
                            item_image_url,
                        }
                    })
                    .collect::<Vec<_>>(),
            ),
            Err(e) => {
                eprintln!("Error fetching order items: {e}");
                return HttpResponse::InternalServerError()
                    .json(ApiResponse::<()>::error("Failed to fetch order items"));
            }
        }
    } else {
        None
    };

    // Delivery tracking — derived from order_status_history, not a separate table.
    let delivery_tracking = if show_tracking {
        match sqlx::query_as::<_, OrderStatusHistory>(
            r#"
            SELECT id, order_id, status, created_at
            FROM order_status_history WHERE order_id = $1
            ORDER BY created_at ASC
            "#,
        )
        .bind(order_id)
        .fetch_all(&**pool)
        .await
        {
            Ok(rows) => Some(
                rows.into_iter()
                    .map(|h| DeliveryTrackingStep {
                        status: h.status.clone(),
                        label: order_status_label(&h.status),
                        completed: true,
                        timestamp: h.created_at,
                    })
                    .collect(),
            ),
            Err(e) => {
                eprintln!("Error fetching order status history: {e}");
                return HttpResponse::InternalServerError()
                    .json(ApiResponse::<()>::error("Failed to fetch order status history"));
            }
        }
    } else {
        None
    };

    // Buyer name + avatar (always needed for the participants list).
    let buyer_row = sqlx::query(
        "SELECT first_name, last_name, phone_number, profile_image_id FROM users WHERE id = $1",
    )
    .bind(order.user_id)
    .fetch_optional(&**pool)
    .await
    .ok()
    .flatten();
    let buyer_name = buyer_row
        .as_ref()
        .map(|r| full_name(r.get("first_name"), r.get("last_name")))
        .unwrap_or_else(|| "Unknown".to_string());
    let buyer_phone: Option<String> = buyer_row.as_ref().and_then(|r| r.get("phone_number"));
    let buyer_profile_image_url: Option<String> = buyer_row
        .as_ref()
        .and_then(|r| r.try_get::<Option<String>, _>("profile_image_id").ok().flatten())
        .filter(|id| !id.is_empty())
        .map(|id| cloudflare_service.get_image_url(&id));

    // Seller (store owner) name.
    let seller_owner_id: Option<Uuid> =
        sqlx::query_scalar("SELECT owner_id FROM stores WHERE id = $1")
            .bind(order.store_id)
            .fetch_optional(&**pool)
            .await
            .ok()
            .flatten();
    let seller_row = if let Some(owner_id) = seller_owner_id {
        sqlx::query(
            "SELECT first_name, last_name, phone_number, profile_image_id FROM users WHERE id = $1",
        )
        .bind(owner_id)
        .fetch_optional(&**pool)
        .await
        .ok()
        .flatten()
    } else {
        None
    };
    let seller_phone: Option<String> = seller_row.as_ref().and_then(|r| r.get("phone_number"));
    let seller_profile_image_url: Option<String> = seller_row
        .as_ref()
        .and_then(|r| r.try_get::<Option<String>, _>("profile_image_id").ok().flatten())
        .filter(|id| !id.is_empty())
        .map(|id| cloudflare_service.get_image_url(&id));

    let mut participants = vec![
        OrderParticipant {
            user_id: order.user_id,
            name: buyer_name.clone(),
            role: "buyer".to_string(),
            profile_image_url: buyer_profile_image_url,
            store_image_url: None,
            access_level: None,
        },
        OrderParticipant {
            user_id: seller_owner_id.unwrap_or(order.store_id),
            name: order.store_name.clone(),
            role: "vendor".to_string(),
            profile_image_url: seller_profile_image_url,
            store_image_url: store_image_url.clone(),
            access_level: None,
        },
    ];

    // Shared participants — included for view_only/full/owner, omitted for
    // updates_only (matches the "tracking only" minimal view).
    if my_access_level != "updates_only" {
        match sqlx::query(
            r#"
            SELECT soa.user_id, soa.access_level, u.first_name, u.last_name, u.profile_image_id
            FROM shared_order_access soa
            JOIN users u ON u.id = soa.user_id
            WHERE soa.order_id = $1
            "#,
        )
        .bind(order_id)
        .fetch_all(&**pool)
        .await
        {
            Ok(rows) => {
                for row in rows {
                    let shared_user_id: Uuid = row.get("user_id");
                    let access_level: String = row.get("access_level");
                    let profile_image_url = row
                        .try_get::<Option<String>, _>("profile_image_id")
                        .ok()
                        .flatten()
                        .filter(|id| !id.is_empty())
                        .map(|id| cloudflare_service.get_image_url(&id));
                    participants.push(OrderParticipant {
                        user_id: shared_user_id,
                        name: full_name(row.get("first_name"), row.get("last_name")),
                        role: "shared".to_string(),
                        profile_image_url,
                        store_image_url: None,
                        access_level: Some(access_level),
                    });
                }
            }
            Err(e) => {
                eprintln!("Error fetching shared order participants: {e}");
            }
        }
    }

    let order_number = format!("#{}", &order.id.to_string()[..8].to_uppercase());

    let response = SharedOrderDetailResponse {
        id: order.id,
        order_number,
        store_image_url,
        total_price: if my_access_level == "updates_only" {
            None
        } else {
            Some(order.total_amount)
        },
        created_at: order.created_at,
        paid_at: if show_full { order.paid_at } else { None },
        my_access_level: my_access_level.clone(),
        participants,
        items,
        delivery_address: order.delivery_address.clone(),
        status: if my_access_level == "updates_only" {
            None
        } else {
            Some(order.status.clone())
        },
        delivery_tracking,
        additional_notes: if show_full {
            order.additional_notes.clone()
        } else {
            None
        },
        buyer: if show_full {
            Some(OrderContact {
                id: order.user_id,
                name: buyer_name,
                phone: buyer_phone,
            })
        } else {
            None
        },
        seller: if show_full {
            seller_owner_id.map(|id| OrderContact {
                id,
                name: order.store_name.clone(),
                phone: seller_phone,
            })
        } else {
            None
        },
    };

    HttpResponse::Ok().json(ApiResponse::success(response, "Order fetched successfully"))
}

#[derive(Debug, serde::Deserialize)]
pub struct ShareOrderRecipient {
    pub user_id: Uuid,
    pub access_level: String, // "view_only" | "updates_only" | "full_access" | "none"
}

#[derive(Debug, serde::Deserialize)]
pub struct ShareOrdersRequest {
    pub order_ids: Vec<Uuid>,
    pub recipients: Vec<ShareOrderRecipient>,
}

#[derive(Debug, serde::Serialize)]
pub struct ShareOrdersResponse {
    pub success: bool,
    pub created_messages: Vec<crate::models::chat::message::MessageDto>,
}

/// Grant (or revoke) read-only access to one or more orders for one or more
/// recipients, and post a `shared_order` chat message announcing each grant.
///
/// Only the buyer or the seller of an order may share it. Sharing reuses the
/// existing generic "custom" chat message type — the shared order's id and
/// access_level ride inside the custom payload rather than a dedicated
/// message_type, since the order-sharing UI doesn't need its own enum
/// variant in the chat pipeline.
pub async fn share_orders(
    pool: web::Data<PgPool>,
    req: web::Json<ShareOrdersRequest>,
    http_req: HttpRequest,
    user_map: web::Data<UserConnMap>,
) -> impl Responder {
    let extensions = http_req.extensions();
    let authenticated_user = match extensions.get::<AuthenticatedUser>() {
        Some(user) => user,
        None => {
            return HttpResponse::Unauthorized()
                .json(ApiResponse::<()>::error("Authentication required"));
        }
    };
    let requester_id = authenticated_user.user_id;
    drop(extensions);

    if req.order_ids.is_empty() || req.recipients.is_empty() {
        return HttpResponse::BadRequest()
            .json(ApiResponse::<()>::error("order_ids and recipients must not be empty"));
    }

    let valid_levels = ["view_only", "updates_only", "full_access", "none"];
    for recipient in &req.recipients {
        if !valid_levels.contains(&recipient.access_level.as_str()) {
            return HttpResponse::BadRequest().json(ApiResponse::<()>::error(
                "access_level must be one of: view_only, updates_only, full_access, none",
            ));
        }
    }

    // Validate the requester is the buyer or seller of every order before
    // making any changes.
    for &order_id in &req.order_ids {
        match resolve_order_access(&pool, order_id, requester_id).await {
            Ok(OrderAccessResult::Owner) => {}
            Ok(OrderAccessResult::NotFound) => {
                return HttpResponse::NotFound()
                    .json(ApiResponse::<()>::error(&format!("Order {} not found", order_id)));
            }
            Ok(_) => {
                return HttpResponse::Forbidden().json(ApiResponse::<()>::error(
                    "Only the buyer or seller of an order can share it",
                ));
            }
            Err(e) => {
                eprintln!("Error validating order ownership: {e}");
                return HttpResponse::InternalServerError()
                    .json(ApiResponse::<()>::error("Database error"));
            }
        }
    }

    let chat_service = crate::services::chat_service::ChatService::new((**pool).clone());
    let mut created_messages = Vec::new();

    for recipient in &req.recipients {
        for &order_id in &req.order_ids {
            if recipient.access_level == "none" {
                if let Err(e) = sqlx::query(
                    "DELETE FROM shared_order_access WHERE order_id = $1 AND user_id = $2",
                )
                .bind(order_id)
                .bind(recipient.user_id)
                .execute(&**pool)
                .await
                {
                    eprintln!("Error revoking order share: {e}");
                    return HttpResponse::InternalServerError()
                        .json(ApiResponse::<()>::error("Failed to revoke access"));
                }
                continue;
            }

            if let Err(e) = sqlx::query(
                r#"
                INSERT INTO shared_order_access (order_id, user_id, granted_by, access_level)
                VALUES ($1, $2, $3, $4)
                ON CONFLICT (order_id, user_id)
                DO UPDATE SET access_level = EXCLUDED.access_level, updated_at = NOW()
                "#,
            )
            .bind(order_id)
            .bind(recipient.user_id)
            .bind(requester_id)
            .bind(&recipient.access_level)
            .execute(&**pool)
            .await
            {
                eprintln!("Error granting order share: {e}");
                return HttpResponse::InternalServerError()
                    .json(ApiResponse::<()>::error("Failed to grant access"));
            }

            let conversation = match chat_service
                .get_or_create_conversation(requester_id, recipient.user_id, None)
                .await
            {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("Error resolving conversation for order share: {e}");
                    return HttpResponse::InternalServerError()
                        .json(ApiResponse::<()>::error("Failed to create chat message"));
                }
            };

            let order_number = format!("#{}", &order_id.to_string()[..8].to_uppercase());
            let payload = serde_json::json!({
                "order_id": order_id,
                "order_number": order_number,
                "access_level": recipient.access_level,
            });

            match chat_service
                .save_custom_message(
                    conversation.id,
                    requester_id,
                    "shared_order".to_string(),
                    payload,
                )
                .await
            {
                Ok((dto, recipient_id)) => {
                    let custom_event_type =
                        dto.custom_payload.as_ref().map(|c| c.event_type.clone());
                    let custom_payload =
                        dto.custom_payload.as_ref().map(|c| c.payload.clone());
                    send_chat_message_notification(
                        &user_map,
                        &recipient_id.to_string(),
                        WsOutgoingMessage::ChatMessageReceived {
                            message_id: dto.id.to_string(),
                            conversation_id: dto
                                .conversation_id
                                .or(dto.group_conversation_id)
                                .unwrap_or_default()
                                .to_string(),
                            sender_id: dto.sender_id.to_string(),
                            sender_name: dto.sender_name.clone(),
                            sender_full_name: dto.sender_full_name.clone(),
                            sender_profile_image_url: dto.sender_profile_image_url.clone(),
                            message_text: None,
                            message_type: dto.message_type.clone(),
                            file_name: None,
                            file_url: None,
                            thumbnail_url: None,
                            mime_type: None,
                            file_size: None,
                            file_duration: None,
                            reply_to: None,
                            is_forwarded: Some(false),
                            created_at: dto.created_at.to_rfc3339(),
                            amount: None,
                            payment_request_id: None,
                            money_status: None,
                            custom_event_type,
                            custom_payload,
                        },
                    );
                    created_messages.push(dto);
                }
                Err(e) => {
                    eprintln!("Error saving shared_order message: {e}");
                    return HttpResponse::InternalServerError()
                        .json(ApiResponse::<()>::error("Failed to create chat message"));
                }
            }
        }
    }

    HttpResponse::Created().json(ShareOrdersResponse {
        success: true,
        created_messages,
    })
}

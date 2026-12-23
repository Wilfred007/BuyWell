use crate::errors::AppError;
use crate::handlers::ws_handler::{MyWebSocket, SendText, WsOutgoingMessage};
use actix::Addr;
use chrono::Utc;
use dashmap::DashMap;
use log::{info, warn};
use sqlx::PgPool;
use std::sync::Arc;
use uuid::Uuid;

/// Handle cart action broadcast to all vendor devices
pub async fn handle_cart_action(
    action: String,
    store_id: String,
    buyer_id: &str,
    item_id: Option<i32>,
    service_id: Option<i32>,
    product_id: Option<i32>,
    quantity: Option<i32>,
    timestamp: Option<String>,
    db: &PgPool,
    user_map: &Arc<DashMap<String, Vec<Addr<MyWebSocket>>>>,
) -> Result<(), AppError> {
    info!(
        "[CartAction] Received action '{}' from buyer {} for store {}",
        action, buyer_id, store_id
    );

    // Parse store_id as UUID
    let store_uuid = Uuid::parse_str(&store_id)
        .map_err(|_| AppError::ValidationError("Invalid store_id format".to_string()))?;

    // Get the vendor (store owner)
    let vendor_id = sqlx::query_scalar!(
        "SELECT owner_id FROM stores WHERE id = $1",
        store_uuid
    )
    .fetch_optional(db)
    .await?
    .ok_or_else(|| AppError::NotFoundError("Store not found".to_string()))?;

    let vendor_id_str = vendor_id.to_string();
    info!(
        "[CartAction] Broadcasting to vendor {} (store owner)",
        vendor_id_str
    );

    // Use provided timestamp or generate new one
    let final_timestamp = timestamp.unwrap_or_else(|| Utc::now().to_rfc3339());

    // If action is REMOVE, delete any associated service quotes
    if action.to_uppercase() == "REMOVE" {
        if let Some(cart_item_id) = item_id {
            let buyer_uuid = Uuid::parse_str(buyer_id)
                .map_err(|_| AppError::ValidationError("Invalid buyer_id format".to_string()))?;

            // Delete quote for this cart item
            let deleted = sqlx::query!(
                "DELETE FROM service_quotes WHERE cart_item_id = $1 AND customer_id = $2 AND store_id = $3",
                cart_item_id,
                buyer_uuid,
                store_uuid
            )
            .execute(db)
            .await?;

            if deleted.rows_affected() > 0 {
                info!(
                    "[CartAction] Deleted service quote for cart_item_id {} (buyer {}, store {})",
                    cart_item_id, buyer_id, store_id
                );
            }
        }
    }

    // Build the broadcast message
    let broadcast_msg = WsOutgoingMessage::CartActionBroadcast {
        customer_id: buyer_id.to_string(),
        action: action.clone(),
        store_id: store_id.clone(),
        item_id,
        service_id,
        product_id,
        quantity,
        timestamp: final_timestamp,
    };

    // Serialize the message
    let msg_json = serde_json::to_string(&broadcast_msg)
        .map_err(|e| AppError::ValidationError(format!("Failed to serialize message: {}", e)))?;

    // Broadcast to ALL vendor's active sessions (multiple devices)
    if let Some(vendor_sessions) = user_map.get(&vendor_id_str) {
        let session_count = vendor_sessions.len();
        info!(
            "[CartAction] Vendor has {} active session(s), broadcasting...",
            session_count
        );

        for (index, session) in vendor_sessions.iter().enumerate() {
            info!(
                "[CartAction] Sending to vendor session {}/{}",
                index + 1,
                session_count
            );

            // Send the message to this session
            session.do_send(SendText(msg_json.clone()));
        }

        info!(
            "[CartAction] Successfully broadcast to {} vendor session(s)",
            session_count
        );
    } else {
        warn!(
            "[CartAction] Vendor {} has no active WebSocket sessions",
            vendor_id_str
        );
    }

    Ok(())
}

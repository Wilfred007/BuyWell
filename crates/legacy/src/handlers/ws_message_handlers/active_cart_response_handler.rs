use crate::errors::AppError;
use crate::handlers::ws_handler::{MyWebSocket, SendText, UserConnMap, WsOutgoingMessage};
use actix::Addr;
use dashmap::DashMap;
use log::{info, warn};
use sqlx::PgPool;
use std::sync::Arc;
use uuid::Uuid;

/// Handle buyer's cart state response and broadcast to all vendor sessions
pub async fn handle_active_cart_response(
    customer_id: String,
    store_id: String,
    cart_data: serde_json::Value,
    db: &PgPool,
    user_map: &Arc<DashMap<String, Vec<Addr<MyWebSocket>>>>,
) -> Result<(), AppError> {
    info!(
        "[ActiveCartResponse] Received cart data from customer {} for store {}",
        customer_id, store_id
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
        "[ActiveCartResponse] Broadcasting cart data to vendor {} (store owner)",
        vendor_id_str
    );

    // Build the broadcast message
    let broadcast_msg = WsOutgoingMessage::CartSyncResponse {
        customer_id: customer_id.clone(),
        store_id: store_id.clone(),
        cart_data,
    };

    // Serialize the message
    let msg_json = serde_json::to_string(&broadcast_msg).map_err(|e| {
        AppError::ValidationError(format!("Failed to serialize message: {}", e))
    })?;

    // Broadcast to ALL vendor's active sessions (multiple devices)
    if let Some(vendor_sessions) = user_map.get(&vendor_id_str) {
        let session_count = vendor_sessions.len();
        info!(
            "[ActiveCartResponse] Vendor has {} active session(s), broadcasting cart data...",
            session_count
        );

        for (index, session) in vendor_sessions.iter().enumerate() {
            info!(
                "[ActiveCartResponse] Sending to vendor session {}/{}",
                index + 1,
                session_count
            );
            session.do_send(SendText(msg_json.clone()));
        }

        info!(
            "[ActiveCartResponse] ✅ Successfully broadcast cart data to {} vendor session(s)",
            session_count
        );
    } else {
        warn!(
            "[ActiveCartResponse] Vendor {} has no active WebSocket sessions",
            vendor_id_str
        );
    }

    Ok(())
}

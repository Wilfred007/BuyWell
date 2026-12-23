use crate::errors::AppError;
use log::{error, info, warn};
use serde_json::json;
use sqlx::PgPool;
use std::sync::Arc;
use uuid::Uuid;

/// Handle vendor's request to sync buyer's cart via silent push
pub async fn handle_request_cart_sync(
    customer_id: String,
    store_id: String,
    vendor_id: &str,
    db: &PgPool,
    config: &crate::config::Config,
) -> Result<(), AppError> {
    info!(
        "[RequestCartSync] Vendor {} requesting cart sync for customer {} (store: {})",
        vendor_id, customer_id, store_id
    );

    // Parse store_id as UUID
    let store_uuid = Uuid::parse_str(&store_id)
        .map_err(|_| AppError::ValidationError("Invalid store_id format".to_string()))?;

    // Verify vendor owns this store
    let store_owner = sqlx::query_scalar!(
        "SELECT owner_id FROM stores WHERE id = $1",
        store_uuid
    )
    .fetch_optional(db)
    .await?
    .ok_or_else(|| AppError::NotFoundError("Store not found".to_string()))?;

    let vendor_uuid = Uuid::parse_str(vendor_id)
        .map_err(|_| AppError::ValidationError("Invalid vendor_id format".to_string()))?;

    if store_owner != vendor_uuid {
        return Err(AppError::ForbiddenError(
            "You do not own this store".to_string(),
        ));
    }

    // Parse customer_id as UUID
    let customer_uuid = Uuid::parse_str(&customer_id)
        .map_err(|_| AppError::ValidationError("Invalid customer_id format".to_string()))?;

    // Get customer's device tokens (both iOS and Android)
    let device_tokens = sqlx::query!(
        r#"
        SELECT 
            apns_token,
            voip_token,
            fcm_token,
            platform
        FROM user_devices
        WHERE user_id = $1
        "#,
        customer_uuid
    )
    .fetch_all(db)
    .await?;

    if device_tokens.is_empty() {
        warn!(
            "[RequestCartSync] Customer {} has no registered device tokens",
            customer_id
        );
        return Err(AppError::NotFoundError(
            "Customer has no registered devices".to_string(),
        ));
    }

    info!(
        "[RequestCartSync] Found {} device token(s) for customer {}",
        device_tokens.len(),
        customer_id
    );

    // Prepare silent push payload
    let data_payload = json!({
        "action": "SYNC_CART_REQUEST",
        "store_id": store_id,
        "customer_id": customer_id,
    });

    // Send silent push to all customer devices
    let apns_service = match crate::services::apns_service::ApnsService::new(config) {
        Ok(service) => service,
        Err(e) => {
            warn!("[RequestCartSync] Failed to initialize APNs service: {}", e);
            return Err(e);
        }
    };
    let firebase_service = crate::services::firebase_service::FirebaseService::new(config);

    let mut sent_count = 0;
    let mut error_count = 0;

    for device in device_tokens {
        match device.platform.as_str() {
            "ios" => {
                // Use apns_token (not voip_token) for silent background pushes
                if let Some(apns_token) = device.apns_token {
                    let token_preview = if apns_token.len() > 8 {
                        &apns_token[..8]
                    } else {
                        &apns_token
                    };
                    info!(
                        "[RequestCartSync] Sending silent APNs push to iOS device: {}...",
                        token_preview
                    );
                    match apns_service
                        .send_silent_background_push(&apns_token, data_payload.clone())
                        .await
                    {
                        Ok(_) => {
                            info!("[RequestCartSync] ✅ Silent APNs push sent successfully");
                            sent_count += 1;
                        }
                        Err(e) => {
                            error!("[RequestCartSync] ❌ Failed to send APNs push: {}", e);
                            error_count += 1;
                        }
                    }
                } else {
                    warn!("[RequestCartSync] iOS device has no apns_token registered");
                }
            }
            "android" => {
                if let Some(fcm_token) = device.fcm_token {
                    let token_preview = if fcm_token.len() > 8 {
                        &fcm_token[..8]
                    } else {
                        &fcm_token
                    };
                    info!(
                        "[RequestCartSync] Sending silent FCM push to Android device: {}...",
                        token_preview
                    );
                    match firebase_service
                        .send_silent_data_push(&fcm_token, data_payload.clone())
                        .await
                    {
                        Ok(_) => {
                            info!("[RequestCartSync] ✅ Silent FCM push sent successfully");
                            sent_count += 1;
                        }
                        Err(e) => {
                            error!("[RequestCartSync] ❌ Failed to send FCM push: {}", e);
                            error_count += 1;
                        }
                    }
                } else {
                    warn!("[RequestCartSync] Android device has no fcm_token registered");
                }
            }
            _ => {
                warn!(
                    "[RequestCartSync] Unknown platform: {:?}",
                    device.platform
                );
            }
        }
    }

    info!(
        "[RequestCartSync] Sent {} silent push(es), {} error(s)",
        sent_count, error_count
    );

    if sent_count == 0 {
        return Err(AppError::InternalServerError(
            "Failed to send any silent push notifications".to_string(),
        ));
    }

    Ok(())
}

use crate::db::DbPool;
use crate::handlers::ws_handler::{UserConnMap, WsOutgoingMessage, SendText};
use log::{error, info, warn};

/// Handle questionnaire_update WebSocket message
/// Updates questionnaire fields for an ongoing batch/keyword call
/// and forwards the update to the currently ringing vendor
pub async fn handle_questionnaire_update(
    channel_id: String,
    caller_id: String,
    urgency_level: Option<String>,
    is_one_time: Option<bool>,
    frequency_type: Option<String>,
    location_type: Option<String>,
    db_pool: &DbPool,
    user_map: &UserConnMap,
) -> Result<(), Box<dyn std::error::Error>> {
    info!(
        "📝 Questionnaire update received for channel {} from caller {}",
        channel_id, caller_id
    );

    // Verify the call exists and the sender is the caller
    let call_exists: Option<(String, String, Option<serde_json::Value>)> = sqlx::query_as(
        r#"
        SELECT caller_id, id_type, dispatch_queue
        FROM calls
        WHERE channel_id = $1
        LIMIT 1
        "#,
    )
    .bind(&channel_id)
    .fetch_optional(db_pool)
    .await?;

    let (db_caller_id, id_type, dispatch_queue) = match call_exists {
        Some(data) => data,
        None => {
            warn!("Call not found for channel_id: {}", channel_id);
            send_error(user_map, &caller_id, "Call not found");
            return Ok(());
        }
    };

    // Verify the sender is the caller
    if db_caller_id != caller_id {
        warn!(
            "Unauthorized questionnaire update attempt: caller {} tried to update call from {}",
            caller_id, db_caller_id
        );
        send_error(user_map, &caller_id, "Unauthorized");
        return Ok(());
    }

    // Verify this is a bulk dispatch call (category_id or keyword_id)
    if id_type != "category_id" && id_type != "keyword_id" {
        warn!(
            "Questionnaire update not supported for id_type: {}",
            id_type
        );
        send_error(
            user_map,
            &caller_id,
            "Questionnaire updates only supported for keyword/category calls",
        );
        return Ok(());
    }

    // Update the calls table with new questionnaire fields
    let mut updates = Vec::new();
    let mut param_count = 1;

    if let Some(ref urgency) = urgency_level {
        updates.push(format!("urgency_level = ${}", param_count));
        param_count += 1;
    }
    if let Some(one_time) = is_one_time {
        updates.push(format!("is_one_time = ${}", param_count));
        param_count += 1;
    }
    if let Some(ref freq) = frequency_type {
        updates.push(format!("frequency_type = ${}", param_count));
        param_count += 1;
    }
    if let Some(ref loc) = location_type {
        updates.push(format!("location_type = ${}", param_count));
        param_count += 1;
    }

    if updates.is_empty() {
        info!("No questionnaire fields to update for channel {}", channel_id);
        return Ok(());
    }

    // Build and execute dynamic UPDATE query
    let update_sql = format!(
        "UPDATE calls SET {} WHERE channel_id = ${}",
        updates.join(", "),
        param_count
    );

    let mut query = sqlx::query(&update_sql);
    
    if let Some(ref urgency) = urgency_level {
        query = query.bind(urgency);
    }
    if let Some(one_time) = is_one_time {
        query = query.bind(one_time);
    }
    if let Some(ref freq) = frequency_type {
        query = query.bind(freq);
    }
    if let Some(ref loc) = location_type {
        query = query.bind(loc);
    }
    query = query.bind(&channel_id);

    match query.execute(db_pool).await {
        Ok(result) => {
            info!(
                "✅ Updated {} call records with questionnaire data for channel {}",
                result.rows_affected(),
                channel_id
            );
        }
        Err(e) => {
            error!("Failed to update questionnaire for channel {}: {}", channel_id, e);
            send_error(user_map, &caller_id, "Failed to update questionnaire");
            return Err(Box::new(e));
        }
    }

    // Forward the update to the currently ringing vendor(s)
    // Parse dispatch_queue to find current candidate
    if let Some(queue) = dispatch_queue {
        if let Some(candidates) = queue.as_array() {
            // Get current attempt index from database
            let current_index: Option<i32> = sqlx::query_scalar(
                "SELECT current_attempt_index FROM calls WHERE channel_id = $1 LIMIT 1",
            )
            .bind(&channel_id)
            .fetch_optional(db_pool)
            .await?;

            let index = current_index.unwrap_or(0) as usize;

            if index < candidates.len() {
                if let Some(candidate) = candidates[index].as_object() {
                    if let Some(vendor_id) = candidate.get("user_id").and_then(|v| v.as_str()) {
                        info!(
                            "📤 Forwarding questionnaire update to vendor {} for channel {}",
                            vendor_id, channel_id
                        );

                        // Send updated questionnaire to vendor via WebSocket
                        if let Some(sessions) = user_map.get(vendor_id) {
                            let update_msg = WsOutgoingMessage::QuestionnaireUpdated {
                                channel_id: channel_id.clone(),
                                urgency_level: urgency_level.clone(),
                                is_one_time,
                                frequency_type: frequency_type.clone(),
                                location_type: location_type.clone(),
                            };

                            if let Ok(json) = serde_json::to_string(&update_msg) {
                                for session in sessions.iter() {
                                    session.do_send(SendText(json.clone()));
                                }
                                info!(
                                    "✅ Sent questionnaire update to vendor {} ({} sessions)",
                                    vendor_id,
                                    sessions.len()
                                );
                            }
                        } else {
                            info!(
                                "Vendor {} not connected via WebSocket, update stored in DB only",
                                vendor_id
                            );
                        }
                    }
                }
            }
        }
    }

    // Send confirmation back to caller
    if let Some(sessions) = user_map.get(&caller_id) {
        let confirm_msg = WsOutgoingMessage::QuestionnaireUpdateConfirmed {
            channel_id,
        };
        if let Ok(json) = serde_json::to_string(&confirm_msg) {
            for session in sessions.iter() {
                session.do_send(SendText(json.clone()));
            }
        }
    }

    Ok(())
}

fn send_error(user_map: &UserConnMap, user_id: &str, message: &str) {
    if let Some(sessions) = user_map.get(user_id) {
        let err = WsOutgoingMessage::Error {
            message: message.to_string(),
            code: None,
        };
        if let Ok(json) = serde_json::to_string(&err) {
            for session in sessions.iter() {
                session.do_send(SendText(json.clone()));
            }
        }
    }
}

use crate::db::DbPool;
use crate::errors::AppError;
use crate::handlers::ws_handler::{send_chat_message_notification, UserConnMap, WsOutgoingMessage};
use crate::middleware::AuthenticatedUser;
use crate::models::location_sharing::{LocationUpdateRequest, StartLocationSharingRequest};
use crate::models::response::ApiResponse;
use crate::services::chat_service::ChatService;
use crate::services::location_sharing_service::LocationSharingService;
use crate::utils::livekit::LiveKitTokenService;
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use log::{info, warn};
use redis::Client as RedisClient;
use uuid::Uuid;

// Extract user ID from authenticated request
fn extract_user_id(req: &HttpRequest) -> Result<Uuid, AppError> {
    let binding = req.extensions();
    let authenticated_user = binding
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Unauthorized".to_string()))?;
    Ok(authenticated_user.user_id)
}

/// Helper function to deliver location sharing started event via LiveKit and WebSocket
async fn smart_deliver_sharing_started(
    session: &crate::models::location_sharing::LocationSharingSessionDto,
    recipient_id: Uuid,
    user_map: &UserConnMap,
    db: &DbPool,
) {
    let recipient_id_str = recipient_id.to_string();

    // Get conversation for room name if conversation_id exists
    if let Some(conversation_id) = session.conversation_id {
        if let Ok(conversation) = sqlx::query_as::<_, crate::models::chat::Conversation>(
            "SELECT * FROM conversations WHERE id = $1",
        )
        .bind(conversation_id)
        .fetch_optional(db)
        .await
        {
            if let Some(conv) = conversation {
                // Try LiveKit data channel if room exists
                if let Some(room_name) = &conv.room_name {
                    match LiveKitTokenService::is_participant_in_room(room_name, &recipient_id_str)
                        .await
                    {
                        Ok(true) => {
                            info!(
                                "Recipient {} is in LiveKit room {}, sending location sharing started via data channel",
                                recipient_id, room_name
                            );

                            let livekit_payload = serde_json::json!({
                                "type": "location_sharing_started",
                                "session_id": session.id.to_string(),
                                "sharer_id": session.sharer_id.to_string(),
                                "sharer_name": session.sharer_name,
                                "sharer_full_name": session.sharer_full_name,
                                "conversation_id": conversation_id.to_string(),
                                "expires_at": session.expires_at.map(|dt| dt.to_rfc3339()),
                            });

                            let payload_bytes =
                                serde_json::to_vec(&livekit_payload).unwrap_or_default();

                            if let Err(e) = LiveKitTokenService::send_data_to_room(
                                room_name,
                                payload_bytes,
                                Some(vec![recipient_id_str.clone()]),
                                Some("location_sharing_started".to_string()),
                            )
                            .await
                            {
                                warn!("LiveKit location sharing started delivery failed: {}", e);
                            } else {
                                info!(
                                    "Location sharing started delivered via LiveKit to recipient {}",
                                    recipient_id
                                );
                            }
                        }
                        _ => {
                            // Recipient not in room, will use WebSocket
                        }
                    }
                }
            }
        }
    }

    // Always send WebSocket notification
    let ws_message = WsOutgoingMessage::LocationSharingStarted {
        session_id: session.id.to_string(),
        sharer_id: session.sharer_id.to_string(),
        sharer_name: session.sharer_name.clone(),
        sharer_full_name: session.sharer_full_name.clone(),
        conversation_id: session.conversation_id.map(|id| id.to_string()),
        expires_at: session.expires_at.map(|dt| dt.to_rfc3339()),
    };

    send_chat_message_notification(user_map, &recipient_id_str, ws_message);
}

/// Helper function to deliver location update via LiveKit and WebSocket
async fn smart_deliver_location_update(
    session_id: Uuid,
    sharer_id: Uuid,
    latitude: f64,
    longitude: f64,
    accuracy: Option<f64>,
    heading: Option<f64>,
    speed: Option<f64>,
    recipient_id: Uuid,
    conversation_id: Option<Uuid>,
    user_map: &UserConnMap,
    db: &DbPool,
) {
    let recipient_id_str = recipient_id.to_string();
    let timestamp = chrono::Utc::now();

    // Try LiveKit data channel if conversation_id exists
    if let Some(conv_id) = conversation_id {
        if let Ok(conversation) = sqlx::query_as::<_, crate::models::chat::Conversation>(
            "SELECT * FROM conversations WHERE id = $1",
        )
        .bind(conv_id)
        .fetch_optional(db)
        .await
        {
            if let Some(conv) = conversation {
                if let Some(room_name) = &conv.room_name {
                    match LiveKitTokenService::is_participant_in_room(room_name, &recipient_id_str)
                        .await
                    {
                        Ok(true) => {
                            info!(
                                "Recipient {} is in LiveKit room {}, sending location update via data channel",
                                recipient_id, room_name
                            );

                            let livekit_payload = serde_json::json!({
                                "type": "location_update",
                                "session_id": session_id.to_string(),
                                "sharer_id": sharer_id.to_string(),
                                "latitude": latitude,
                                "longitude": longitude,
                                "accuracy": accuracy,
                                "heading": heading,
                                "speed": speed,
                                "timestamp": timestamp.to_rfc3339(),
                            });

                            let payload_bytes =
                                serde_json::to_vec(&livekit_payload).unwrap_or_default();

                            if let Err(e) = LiveKitTokenService::send_data_to_room(
                                room_name,
                                payload_bytes,
                                Some(vec![recipient_id_str.clone()]),
                                Some("location_update".to_string()),
                            )
                            .await
                            {
                                warn!("LiveKit location update delivery failed: {}", e);
                            } else {
                                info!(
                                    "Location update delivered via LiveKit to recipient {}",
                                    recipient_id
                                );
                            }
                        }
                        _ => {
                            // Recipient not in room, will use WebSocket
                        }
                    }
                }
            }
        }
    }

    // Always send WebSocket notification
    let ws_message = WsOutgoingMessage::LocationUpdateReceived {
        session_id: session_id.to_string(),
        sharer_id: sharer_id.to_string(),
        latitude,
        longitude,
        accuracy,
        heading,
        speed,
        timestamp: timestamp.to_rfc3339(),
    };

    send_chat_message_notification(user_map, &recipient_id_str, ws_message);
}

/// Helper function to deliver location sharing ended event via LiveKit and WebSocket
async fn smart_deliver_sharing_ended(
    session_id: Uuid,
    sharer_id: Uuid,
    recipient_id: Uuid,
    conversation_id: Option<Uuid>,
    user_map: &UserConnMap,
    db: &DbPool,
) {
    let recipient_id_str = recipient_id.to_string();

    // Try LiveKit data channel if conversation_id exists
    if let Some(conv_id) = conversation_id {
        if let Ok(conversation) = sqlx::query_as::<_, crate::models::chat::Conversation>(
            "SELECT * FROM conversations WHERE id = $1",
        )
        .bind(conv_id)
        .fetch_optional(db)
        .await
        {
            if let Some(conv) = conversation {
                if let Some(room_name) = &conv.room_name {
                    match LiveKitTokenService::is_participant_in_room(room_name, &recipient_id_str)
                        .await
                    {
                        Ok(true) => {
                            info!(
                                "Recipient {} is in LiveKit room {}, sending location sharing ended via data channel",
                                recipient_id, room_name
                            );

                            let livekit_payload = serde_json::json!({
                                "type": "location_sharing_ended",
                                "session_id": session_id.to_string(),
                                "sharer_id": sharer_id.to_string(),
                            });

                            let payload_bytes =
                                serde_json::to_vec(&livekit_payload).unwrap_or_default();

                            if let Err(e) = LiveKitTokenService::send_data_to_room(
                                room_name,
                                payload_bytes,
                                Some(vec![recipient_id_str.clone()]),
                                Some("location_sharing_ended".to_string()),
                            )
                            .await
                            {
                                warn!("LiveKit location sharing ended delivery failed: {}", e);
                            } else {
                                info!(
                                    "Location sharing ended delivered via LiveKit to recipient {}",
                                    recipient_id
                                );
                            }
                        }
                        _ => {
                            // Recipient not in room, will use WebSocket
                        }
                    }
                }
            }
        }
    }

    // Always send WebSocket notification
    let ws_message = WsOutgoingMessage::LocationSharingEnded {
        session_id: session_id.to_string(),
        sharer_id: sharer_id.to_string(),
    };

    send_chat_message_notification(user_map, &recipient_id_str, ws_message);
}

/// POST /v1/chat/location/start - Start location sharing
pub async fn start_location_sharing(
    req: HttpRequest,
    db: web::Data<DbPool>,
    redis: web::Data<RedisClient>,
    user_map: web::Data<UserConnMap>,
    body: web::Json<StartLocationSharingRequest>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let request = body.into_inner();

    let location_service =
        LocationSharingService::new(db.get_ref().clone(), redis.get_ref().clone());
    let chat_service = ChatService::new(db.get_ref().clone());

    // Start sharing session
    let session = location_service.start_sharing(user_id, &request).await?;

    // Create location sharing message in conversation
    if let Some(conversation_id) = session.conversation_id {
        let _ = chat_service
            .create_or_update_location_sharing_message(
                conversation_id,
                user_id,
                session.id,
                "active",
                None, // No final location yet
                None,
                session.started_at,
                None, // Not ended yet
                None, // New message
            )
            .await;
    }

    // Deliver sharing started notification to recipient
    smart_deliver_sharing_started(
        &session,
        request.recipient_id,
        user_map.get_ref(),
        db.get_ref(),
    )
    .await;

    Ok(HttpResponse::Ok().json(ApiResponse::success(session, "Location sharing started")))
}

/// POST /v1/chat/location/{session_id}/stop - Stop location sharing
pub async fn stop_location_sharing(
    req: HttpRequest,
    db: web::Data<DbPool>,
    redis: web::Data<RedisClient>,
    user_map: web::Data<UserConnMap>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let session_id = path.into_inner();

    let location_service =
        LocationSharingService::new(db.get_ref().clone(), redis.get_ref().clone());
    let chat_service = ChatService::new(db.get_ref().clone());

    // Get session before stopping to get recipient_id and conversation_id
    let session = location_service.get_session(session_id).await?;
    let recipient_id = session.recipient_id;
    let conversation_id = session.conversation_id;
    let started_at = session.started_at;

    // Get final location from Redis before stopping (if available)
    let final_location = match location_service
        .get_location_history(session_id, user_id)
        .await
    {
        Ok(updates) => {
            info!(
                "Retrieved {} location updates for session {}",
                updates.len(),
                session_id
            );
            // Get the last (most recent) update
            updates.last().map(|update| {
                info!(
                    "Final location: lat={}, lng={}",
                    update.latitude, update.longitude
                );
                (update.latitude, update.longitude)
            })
        }
        Err(e) => {
            warn!(
                "Failed to get location history for session {}: {}",
                session_id, e
            );
            None
        }
    };

    // Stop sharing (this deletes Redis data)
    location_service.stop_sharing(session_id, user_id).await?;

    // Update location sharing message in conversation
    if let Some(conv_id) = conversation_id {
        // Try to find existing message
        let existing_message = chat_service
            .get_location_sharing_message_by_session(session_id)
            .await
            .ok()
            .flatten();

        let ended_at = chrono::Utc::now();

        // Extract final location coordinates if available
        let (final_lat, final_lng) = final_location.unwrap_or((0.0, 0.0));

        // Only include coordinates if we have a valid location (not 0,0 which is in the ocean)
        // and if final_location was actually Some (meaning we got updates from Redis)
        let include_final_location =
            final_location.is_some() && (final_lat != 0.0 || final_lng != 0.0);

        let _ = chat_service
            .create_or_update_location_sharing_message(
                conv_id,
                user_id,
                session_id,
                "ended",
                if include_final_location {
                    Some(final_lat)
                } else {
                    None
                },
                if include_final_location {
                    Some(final_lng)
                } else {
                    None
                },
                started_at,
                Some(ended_at),
                existing_message.map(|m| m.id), // Update existing message if found
            )
            .await;
    }

    // Deliver sharing ended notification to recipient
    smart_deliver_sharing_ended(
        session_id,
        user_id,
        recipient_id,
        conversation_id,
        user_map.get_ref(),
        db.get_ref(),
    )
    .await;

    Ok(HttpResponse::Ok().json(ApiResponse::<()>::message_only("Location sharing stopped")))
}

/// POST /v1/chat/location/{session_id}/pause - Pause location sharing
pub async fn pause_location_sharing(
    req: HttpRequest,
    db: web::Data<DbPool>,
    redis: web::Data<RedisClient>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let session_id = path.into_inner();

    let location_service =
        LocationSharingService::new(db.get_ref().clone(), redis.get_ref().clone());

    location_service.pause_sharing(session_id, user_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::<()>::message_only("Location sharing paused")))
}

/// POST /v1/chat/location/{session_id}/resume - Resume location sharing
pub async fn resume_location_sharing(
    req: HttpRequest,
    db: web::Data<DbPool>,
    redis: web::Data<RedisClient>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let session_id = path.into_inner();

    let location_service =
        LocationSharingService::new(db.get_ref().clone(), redis.get_ref().clone());

    location_service.resume_sharing(session_id, user_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::<()>::message_only("Location sharing resumed")))
}

/// GET /v1/chat/location/sessions - Get active location sharing sessions
pub async fn get_active_sessions(
    req: HttpRequest,
    db: web::Data<DbPool>,
    redis: web::Data<RedisClient>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;

    let location_service =
        LocationSharingService::new(db.get_ref().clone(), redis.get_ref().clone());

    let sessions = location_service
        .get_active_sessions_for_user(user_id)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(sessions, "Active sessions retrieved")))
}

/// POST /v1/chat/location/{session_id}/update - Send location update
pub async fn send_location_update(
    req: HttpRequest,
    db: web::Data<DbPool>,
    redis: web::Data<RedisClient>,
    user_map: web::Data<UserConnMap>,
    path: web::Path<Uuid>,
    body: web::Json<LocationUpdateRequest>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let session_id = path.into_inner();
    let update_request = body.into_inner();

    let location_service =
        LocationSharingService::new(db.get_ref().clone(), redis.get_ref().clone());

    // Get session to get recipient_id and conversation_id
    let session = location_service.get_session(session_id).await?;
    let recipient_id = session.recipient_id;
    let conversation_id = session.conversation_id;

    // Store location update
    let update = location_service
        .store_location_update(
            session_id,
            user_id,
            update_request.latitude,
            update_request.longitude,
            update_request.accuracy,
            update_request.heading,
            update_request.speed,
        )
        .await?;

    // Deliver location update to recipient
    smart_deliver_location_update(
        session_id,
        user_id,
        update_request.latitude,
        update_request.longitude,
        update_request.accuracy,
        update_request.heading,
        update_request.speed,
        recipient_id,
        conversation_id,
        user_map.get_ref(),
        db.get_ref(),
    )
    .await;

    Ok(HttpResponse::Ok().json(ApiResponse::success(update, "Location update sent")))
}

/// GET /v1/chat/location/{session_id}/history - Get location history for a session (from Redis)
pub async fn get_location_history(
    req: HttpRequest,
    db: web::Data<DbPool>,
    redis: web::Data<RedisClient>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let session_id = path.into_inner();

    let location_service =
        LocationSharingService::new(db.get_ref().clone(), redis.get_ref().clone());

    let history = location_service
        .get_location_history(session_id, user_id)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(history, "Location history retrieved")))
}

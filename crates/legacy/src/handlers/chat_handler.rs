use crate::config::Config;
use crate::db::DbPool;
use crate::errors::AppError;
use crate::handlers::ws_handler::{send_chat_message_notification, UserConnMap, WsOutgoingMessage};
use crate::middleware::AuthenticatedUser;
use crate::models::chat::{
    EditMessageRequest, ForwardMessageRequest, MarkMessagesReadRequest, SendAudioMessageRequest,
    SendBroadcastRequest, SendFileMessageRequest, SendMessageRequest, SendReplyMessageRequest,
};
use crate::models::response::ApiResponse;
use crate::models::store::notification::NotificationCreateRequest;
use crate::services::chat_assignment_service::ChatAssignmentService;
use crate::services::chat_service::ChatService;
use crate::services::cloudflare_service::{CloudflareService, ImageOwnerType, ImageType};
use crate::services::conversation_consolidation_service::ConversationSource;
use crate::services::typesense_service::TypesenseService;
use crate::services::KeywordChatService;
use crate::services::NotificationService;
use crate::services::GroupChatService;
use crate::utils::chat_assignment_notifications::broadcast_chat_assigned;
use crate::utils::livekit::LiveKitTokenService;
use crate::utils::ws::get_store_owner_id_from_uuid;
use actix_multipart::Multipart;
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use bytes::BytesMut;
use futures::TryStreamExt;
use livekit_api::access_token::VideoGrants;
use log::{error, info, warn};
use redis::Client as RedisClient;
use serde_json::json;
use sqlx::Row;
use std::collections::HashSet;
use std::env;
use std::sync::Arc;
use uuid::Uuid;

// Extract user ID from authenticated request
fn extract_user_id(req: &HttpRequest) -> Result<Uuid, AppError> {
    info!("extract_user_id (chat): called");
    let binding = req.extensions();
    let authenticated_user = binding
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Unauthorized".to_string()))?;
    info!(
        "extract_user_id (chat): found AuthenticatedUser for user_id: {}",
        authenticated_user.user_id
    );
    Ok(authenticated_user.user_id)
}

/// Helper function to create a Firebase notification for a chat message
async fn create_chat_notification(
    db: &DbPool,
    redis: &RedisClient,
    config: &Config,
    recipient_id: Uuid,
    sender_name: Option<String>,
    sender_full_name: Option<String>,
    message_type: &str,
    message_text: Option<String>,
    conversation_id: Uuid,
    message_id: Uuid,
    store_id: Option<Uuid>,
) {
    let notification_service =
        NotificationService::new(db.clone(), Arc::new(redis.clone()), config.clone());

    // Build notification title from sender name
    let title = sender_full_name
        .clone()
        .or(sender_name.clone())
        .unwrap_or_else(|| "New Message".to_string());

    // Build notification message based on message type
    let notification_message = match message_type {
        "text" => {
            let text = message_text
                .clone()
                .unwrap_or_else(|| "New message".to_string());
            // Truncate long messages (max 100 chars for notification preview)
            if text.len() > 100 {
                format!("{}...", &text[..100])
            } else {
                text
            }
        }
        "audio" => "sent an audio message".to_string(),
        "image" => "sent an image".to_string(),
        "video" => "sent a video".to_string(),
        "file" | "document" => "sent a file".to_string(),
        "money_request" => "requested money from you".to_string(),
        "money_sent" => "sent you money".to_string(),
        _ => "sent a message".to_string(),
    };

    // Build notification metadata
    let metadata = json!({
        "conversation_id": conversation_id.to_string(),
        "message_id": message_id.to_string(),
        "message_type": message_type,
        "sender_name": sender_name,
        "sender_full_name": sender_full_name,
        "message_preview": message_text.unwrap_or_default(),
    });

    let notification_request = NotificationCreateRequest {
        user_id: recipient_id,
        store_id,
        notification_type: "CHAT_MESSAGE".to_string(),
        title,
        message: notification_message,
        metadata: Some(metadata),
    };

    // Create notification (non-blocking, log errors but don't fail)
    if let Err(e) = notification_service
        .create_notification(notification_request)
        .await
    {
        warn!("Failed to create chat notification: {}", e);
    } else {
        info!(
            "Created chat notification for recipient: {}, conversation: {}",
            recipient_id, conversation_id
        );
    }
}

/// Smart message delivery: Try LiveKit first, fallback to WebSocket, then Firebase
async fn smart_deliver_message(
    message: &crate::models::chat::MessageDto,
    conversation: &crate::models::chat::Conversation,
    recipient_id: Uuid,
    user_map: &UserConnMap,
    db: &DbPool,
    redis: &RedisClient,
    config: &Config,
    store_id: Option<Uuid>,
) {
    let recipient_id_str = recipient_id.to_string();
    let mut delivered_via_livekit = false;

    // 1. Try LiveKit data channel if room exists
    if let Some(room_name) = &conversation.room_name {
        // Check if recipient is in the LiveKit room
        match LiveKitTokenService::is_participant_in_room(room_name, &recipient_id_str).await {
            Ok(true) => {
                info!(
                    "Recipient {} is in LiveKit room {}, attempting data channel delivery",
                    recipient_id, room_name
                );

                // Prepare message payload for LiveKit
                let livekit_payload = serde_json::json!({
                    "type": "chat_message",
                    "message": {
                        "id": message.id.to_string(),
                        "conversation_id": message.conversation_id.or(message.group_conversation_id).unwrap_or_default().to_string(),
                        "sender_id": message.sender_id.to_string(),
                        "sender_name": message.sender_name,
                        "sender_full_name": message.sender_full_name,
                        "sender_profile_image_url": message.sender_profile_image_url,
                        "message_text": message.message_text,
                        "message_type": message.message_type,
                        "file_name": message.file_name,
                        "file_url": message.file_url,
                        "file_size": message.file_size,
                        "mime_type": message.mime_type,
                        "file_duration": message.file_duration,
                        "thumbnail_url": message.thumbnail_url,
                        "reply_to": message.reply_to,
                        "is_forwarded": message.is_forwarded,
                        "created_at": message.created_at.to_rfc3339(),
                    }
                });

                let payload_bytes = serde_json::to_vec(&livekit_payload).unwrap_or_default();

                // Send via LiveKit data channel
                match LiveKitTokenService::send_data_to_room(
                    room_name,
                    payload_bytes,
                    Some(vec![recipient_id_str.clone()]), // Send only to specific recipient
                    Some("chat_message".to_string()),
                )
                .await
                {
                    Ok(_) => {
                        info!(
                            "Message {} delivered via LiveKit to recipient {}",
                            message.id, recipient_id
                        );
                        delivered_via_livekit = true;
                        // Still send Firebase as backup for offline delivery
                    }
                    Err(e) => {
                        warn!(
                            "LiveKit delivery failed for message {}: {}, falling back to WebSocket",
                            message.id, e
                        );
                    }
                }
            }
            Ok(false) => {
                info!(
                    "Recipient {} not in LiveKit room {}, using WebSocket/Firebase",
                    recipient_id, room_name
                );
            }
            Err(e) => {
                warn!(
                    "Failed to check participant presence in room {}: {}, using fallback",
                    room_name, e
                );
            }
        }
    }

    // 2. Always send WebSocket notification (instant for online users not in LiveKit)
    let reply_to_json = message
        .reply_to
        .as_ref()
        .map(|r| serde_json::to_value(r).unwrap_or(serde_json::Value::Null));
    let ws_message = WsOutgoingMessage::ChatMessageReceived {
        message_id: message.id.to_string(),
        conversation_id: message.conversation_id.or(message.group_conversation_id).unwrap_or_default().to_string(),
        sender_id: message.sender_id.to_string(),
        sender_name: message.sender_name.clone(),
        sender_full_name: message.sender_full_name.clone(),
        sender_profile_image_url: message.sender_profile_image_url.clone(),
        message_text: message.message_text.clone(),
        message_type: message.message_type.clone(),
        file_name: message.file_name.clone(),
        file_url: message.file_url.clone(),
        thumbnail_url: message.thumbnail_url.clone(),
        mime_type: message.mime_type.clone(),
        file_size: message.file_size,
        file_duration: message.file_duration,
        reply_to: reply_to_json,
        is_forwarded: Some(message.is_forwarded),
        created_at: message.created_at.to_rfc3339(),
        amount: None,
        payment_request_id: None,
        money_status: None,
        custom_event_type: None,
        custom_payload: None,
    };

    send_chat_message_notification(user_map, &recipient_id_str, ws_message);

    // 3. Always create Firebase notification (for fully offline users)
    create_chat_notification(
        db,
        redis,
        config,
        recipient_id,
        message.sender_name.clone(),
        message.sender_full_name.clone(),
        &message.message_type,
        message.message_text.clone(),
        message.conversation_id.unwrap_or_default(),
        message.id,
        store_id,
    )
    .await;

    if delivered_via_livekit {
        info!(
            "Message {} delivered via LiveKit + WebSocket + Firebase (multi-channel)",
            message.id
        );
    }
}

/// POST /v1/chat/messages - send a text message (creates conversation if needed)
pub async fn send_message(
    req: HttpRequest,
    db: web::Data<DbPool>,
    redis: web::Data<RedisClient>,
    config: web::Data<Config>,
    user_map: web::Data<UserConnMap>,
    assignment_service: web::Data<Arc<ChatAssignmentService>>,
    group_service: web::Data<GroupChatService>,
    body: web::Json<SendMessageRequest>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let chat_service = ChatService::new(db.get_ref().clone());
    let mut request = body.into_inner();

    // Normalize message_type, defaulting to "text" when omitted.
    let message_type = request
        .message_type
        .clone()
        .unwrap_or(crate::models::chat::MessageType::Text.as_str().to_string());

    // For cart messages, require a cart payload and serialize it into message_text
    // so it can be encrypted and stored in messages.encrypted_message.
    if message_type == crate::models::chat::MessageType::Cart.as_str() {
        let cart_payload = request.cart.clone().ok_or_else(|| {
            AppError::ValidationError(
                "cart payload is required when message_type is 'cart'".to_string(),
            )
        })?;

        // Basic structural sanity check: ensure there's at least an `items` array if present
        if let Some(items) = cart_payload.get("items") {
            if !items.is_array() || items.as_array().map(|a| a.is_empty()).unwrap_or(true) {
                return Err(AppError::ValidationError(
                    "cart.items must be a non-empty array".to_string(),
                ));
            }
        }

        let cart_json = serde_json::to_string(&cart_payload)
            .map_err(|e| AppError::ValidationError(format!("Invalid cart payload JSON: {}", e)))?;

        request.message_text = cart_json;
        // Ensure downstream uses the resolved message_type
        request.message_type = Some(message_type.clone());
    }

    // Validate that queue-based chats (keyword/category) are not mixed with direct store/user chats.
    // If keyword_id or store_category_id is provided, conversation_id/recipient_id/store_id must all be absent.
    let has_keyword = request.keyword_id.is_some();
    let has_category = request.store_category_id.is_some();
    let has_direct_target = request.conversation_id.is_some()
        || request.recipient_id.is_some()
        || request.store_id.is_some();

    // Cannot mix keyword/category with direct conversation/store/user targeting
    if (has_keyword || has_category) && has_direct_target {
        return Err(AppError::BadRequestError(
            "keyword_id/store_category_id cannot be combined with conversation_id, recipient_id, or store_id"
                .to_string(),
        ));
    }

    // Cannot provide both keyword_id and store_category_id at the same time
    if has_keyword && has_category {
        return Err(AppError::BadRequestError(
            "Provide either keyword_id or store_category_id, not both".to_string(),
        ));
    }

    // If this is a keyword/category-based chat (no explicit recipient or store),
    // handle it via the keyword/category queue flow instead of creating a conversation immediately.
    if request.conversation_id.is_none()
        && request.recipient_id.is_none()
        && request.store_id.is_none()
        && (has_keyword || has_category)
    {
        info!("============================================================");
        info!("[ChatHandler] KEYWORD/CATEGORY CHAT REQUEST RECEIVED");
        info!("============================================================");
        info!("[ChatHandler] User ID: {}", user_id);
        info!("[ChatHandler] Keyword ID: {:?}", request.keyword_id);
        info!("[ChatHandler] Category ID: {:?}", request.store_category_id);
        info!(
            "[ChatHandler] Message: {}...",
            request.message_text.chars().take(50).collect::<String>()
        );

        let keyword_id = request.keyword_id;
        let store_category_id = request.store_category_id;

        // Create KeywordChatService with Typesense for store discovery
        let typesense_service = TypesenseService::new(config.get_ref().clone());
        let keyword_chat_service =
            KeywordChatService::new_with_typesense(db.get_ref().clone(), typesense_service);

        let payload = crate::models::chat::StartKeywordChatRequest {
            keyword_id,
            store_category_id,
            message_text: request.message_text.clone(),
            latitude: None,
            longitude: None,
        };

        info!("[ChatHandler] Calling KeywordChatService.create_or_append_request...");
        let (dto, is_new_request) = keyword_chat_service
            .create_or_append_request(user_id, &payload)
            .await?;

        if is_new_request {
            info!(
                "[ChatHandler] ✓ NEW request created! Request ID: {}",
                dto.id
            );

            // Notify vendors via WebSocket only for NEW requests
            info!("[ChatHandler] Sending WebSocket notifications to vendor store owners...");

            // Get targets for this request to find store owner IDs
            let targets: Vec<(Uuid, Uuid)> = sqlx::query_as(
                r#"
                SELECT t.store_id, s.owner_id
                FROM keyword_category_chat_request_targets t
                JOIN stores s ON s.id = t.store_id
                WHERE t.request_id = $1
                "#,
            )
            .bind(dto.id)
            .fetch_all(db.get_ref())
            .await
            .unwrap_or_default();

            info!(
                "[ChatHandler] Found {} vendor targets to notify",
                targets.len()
            );

            // Send to each store owner with store-specific notification
            for (store_id, owner_id) in &targets {
                info!(
                    "[ChatHandler] → Sending notification to owner {} (store {})",
                    owner_id, store_id
                );

                // Create notification with the specific target_store_id for this vendor
                let ws_notification = WsOutgoingMessage::NewChatRequest {
                    request_id: dto.id.to_string(),
                    user_id: user_id.to_string(),
                    keyword_id: dto.keyword_id.map(|k| k.to_string()),
                    keyword_name: dto.keyword_name.clone(),
                    keyword_image_url: dto.keyword_image_url.clone(),
                    store_category_id: dto.store_category_id,
                    initial_message_text: dto.initial_message_text.clone(),
                    expires_at: dto.expires_at.to_rfc3339(),
                    target_store_id: store_id.to_string(), // Include the store_id this request targets
                };

                send_chat_message_notification(
                    user_map.get_ref(),
                    &owner_id.to_string(),
                    ws_notification,
                );
            }
        } else {
            info!(
                "[ChatHandler] ✓ Message appended to EXISTING request {}",
                dto.id
            );
            // For appended messages, we could optionally send an update notification to vendors
            // but for now, we just append silently - vendors will see all messages when they view the request
        }

        info!("============================================================");

        return Ok(HttpResponse::Ok().json(ApiResponse::success(
            dto,
            if is_new_request {
                "Keyword chat request created"
            } else {
                "Message added to existing request"
            },
        )));
    }

    // Group conversations: a message targeting a group conversation_id fans out to every
    // other active member. Group sends have no recipient/store resolution or auto-assignment.
    if let Some(conv_id) = request.conversation_id {
        if group_service.is_group_conversation(conv_id).await? {
            info!("Sending group message to conversation {}", conv_id);

            // Only active members may post.
            group_service.verify_participant(conv_id, user_id).await?;

            let message = chat_service.send_text_message(user_id, &request).await?;

            // Fan out the received-message event to every other active participant.
            let participant_ids = group_service.get_active_participants(conv_id).await?;
            let reply_to_json = message
                .reply_to
                .as_ref()
                .map(|r| serde_json::to_value(r).unwrap_or(serde_json::Value::Null));

            for recipient_id in participant_ids {
                if recipient_id == user_id {
                    continue;
                }

                let ws_message = WsOutgoingMessage::ChatMessageReceived {
                    message_id: message.id.to_string(),
                    conversation_id: conv_id.to_string(),
                    sender_id: user_id.to_string(),
                    sender_name: message.sender_name.clone(),
                    sender_full_name: message.sender_full_name.clone(),
                    sender_profile_image_url: message.sender_profile_image_url.clone(),
                    message_text: message.message_text.clone(),
                    message_type: message.message_type.clone(),
                    file_name: message.file_name.clone(),
                    file_url: message.file_url.clone(),
                    thumbnail_url: message.thumbnail_url.clone(),
                    mime_type: message.mime_type.clone(),
                    file_size: message.file_size,
                    file_duration: message.file_duration,
                    reply_to: reply_to_json.clone(),
                    is_forwarded: Some(message.is_forwarded),
                    created_at: message.created_at.to_rfc3339(),
                    amount: None,
                    payment_request_id: None,
                    money_status: None,
                    custom_event_type: None,
                    custom_payload: None,
                };
                send_chat_message_notification(
                    user_map.get_ref(),
                    &recipient_id.to_string(),
                    ws_message,
                );

                // Push/Firebase notification for offline members.
                create_chat_notification(
                    db.get_ref(),
                    redis.get_ref(),
                    config.get_ref(),
                    recipient_id,
                    message.sender_name.clone(),
                    message.sender_full_name.clone(),
                    &message.message_type,
                    message.message_text.clone(),
                    conv_id,
                    message.id,
                    None,
                )
                .await;
            }

            return Ok(HttpResponse::Ok().json(ApiResponse::success(message, "Message sent successfully")));
        }
    }

    // Store the original store_id before resolving
    let store_id = request.store_id;

    // Auto-resolve store_id to owner_id if store_id is provided and recipient_id is not
    let recipient_id = match (request.recipient_id, request.store_id) {
        (Some(rid), _) => {
            // recipient_id explicitly provided, use it
            rid
        }
        (None, Some(sid)) => {
            // store_id provided but no recipient_id - resolve to owner
            info!("Resolving store_id {} to owner_id for chat", sid);
            match get_store_owner_id_from_uuid(db.get_ref(), sid).await {
                Ok(owner_id) => {
                    info!("Resolved store_id {} to owner_id {}", sid, owner_id);
                    owner_id
                }
                Err(e) => {
                    error!("Failed to resolve store_id {}: {}", sid, e);
                    return Err(e);
                }
            }
        }
        (None, None) => {
            return Err(AppError::BadRequestError(
                "Either recipient_id or store_id must be provided".to_string(),
            ));
        }
    };

    // Update request with resolved recipient_id
    request.recipient_id = Some(recipient_id);

    // When message_type is "custom", persist via save_custom_message so payload is stored and returned
    if message_type == crate::models::chat::MessageType::Custom.as_str()
        && request.custom_event_type.is_some()
    {
        let event_type = request.custom_event_type.clone().unwrap();
        let payload = request
            .custom_payload
            .clone()
            .unwrap_or(serde_json::Value::Null);

        let conversation = if let Some(conv_id) = request.conversation_id {
            chat_service
                .assert_conversation_participant(conv_id, user_id)
                .await?
        } else {
            chat_service
                .get_or_create_conversation(user_id, recipient_id, store_id)
                .await?
        };

        let (dto, _) = chat_service
            .save_custom_message(conversation.id, user_id, event_type, payload)
            .await?;

        // Auto-assign conversation if it's a store conversation and not already assigned
        if let Some(sid) = store_id {
            let has_assignment = sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS(SELECT 1 FROM chat_assignments WHERE conversation_id = $1 AND status = 'active')",
            )
            .bind(dto.conversation_id.unwrap_or_default())
            .fetch_one(db.get_ref())
            .await
            .unwrap_or(false);

            if !has_assignment {
                if let Ok(Some(assignment)) = assignment_service
                    .auto_assign_conversation(dto.conversation_id.unwrap_or_default(), sid)
                    .await
                {
                    let _ = broadcast_chat_assigned(
                        user_map.get_ref(),
                        db.get_ref(),
                        dto.conversation_id.unwrap_or_default(),
                        assignment.assigned_to,
                        None,
                        "auto",
                        sid,
                    )
                    .await;
                }
            }
        }

        // Send WebSocket notification to recipient (with custom payload so they see it immediately)
        let recipient_id_str = recipient_id.to_string();
        let reply_to_json = dto
            .reply_to
            .as_ref()
            .map(|r| serde_json::to_value(r).unwrap_or(serde_json::Value::Null));
        let custom_event_type_ws = dto.custom_payload.as_ref().map(|c| c.event_type.clone());
        let custom_payload_ws = dto.custom_payload.as_ref().map(|c| c.payload.clone());
        let ws_message = WsOutgoingMessage::ChatMessageReceived {
            message_id: dto.id.to_string(),
            conversation_id: dto.conversation_id.or(dto.group_conversation_id).unwrap_or_default().to_string(),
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
            reply_to: reply_to_json,
            is_forwarded: Some(dto.is_forwarded),
            created_at: dto.created_at.to_rfc3339(),
            amount: None,
            payment_request_id: None,
            money_status: None,
            custom_event_type: custom_event_type_ws,
            custom_payload: custom_payload_ws,
        };
        send_chat_message_notification(user_map.get_ref(), &recipient_id_str, ws_message);

        create_chat_notification(
            db.get_ref(),
            redis.get_ref(),
            config.get_ref(),
            recipient_id,
            dto.sender_name.clone(),
            dto.sender_full_name.clone(),
            &dto.message_type,
            None,
            dto.conversation_id.unwrap_or_default(),
            dto.id,
            store_id,
        )
        .await;

        return Ok(HttpResponse::Ok().json(ApiResponse::success(dto, "Message sent successfully")));
    }

    let message = chat_service.send_text_message(user_id, &request).await?;

    // Auto-assign conversation if it's a store conversation and not already assigned
    if let Some(sid) = store_id {
        info!(
            "[Auto-Assignment] [Text] Checking conversation {} for store {}",
            message.conversation_id.unwrap_or_default(), sid
        );

        // Check if conversation already has an assignment
        let has_assignment = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM chat_assignments WHERE conversation_id = $1 AND status = 'active')"
        )
        .bind(message.conversation_id.unwrap_or_default())
        .fetch_one(db.get_ref())
        .await
        .unwrap_or(false);

        if has_assignment {
            info!(
                "[Auto-Assignment] [Text] Conversation {} already has an active assignment, skipping auto-assignment",
                message.conversation_id.unwrap_or_default()
            );
        } else {
            info!(
                "[Auto-Assignment] [Text] Conversation {} has no assignment, attempting auto-assignment to store {}",
                message.conversation_id.unwrap_or_default(), sid
            );

            // Only auto-assign if no assignment exists
            match assignment_service
                .auto_assign_conversation(message.conversation_id.unwrap_or_default(), sid)
                .await
            {
                Ok(Some(assignment)) => {
                    // Fetch team member name for detailed logging
                    let team_member_name = sqlx::query_scalar::<_, String>(
                        "SELECT COALESCE(first_name || ' ' || last_name, first_name, email, 'Unknown') 
                         FROM users WHERE id = $1"
                    )
                    .bind(assignment.assigned_to)
                    .fetch_optional(db.get_ref())
                    .await
                    .unwrap_or_else(|_| None)
                    .unwrap_or_else(|| "Unknown".to_string());

                    info!(
                        "[Auto-Assignment] [Text] ✅ Successfully auto-assigned conversation {} to team member: {} (ID: {}, assignment_id: {})",
                        message.conversation_id.unwrap_or_default(),
                        team_member_name,
                        assignment.assigned_to,
                        assignment.id
                    );
                    // Notify the assigned team member via WebSocket
                    broadcast_chat_assigned(
                        user_map.get_ref(),
                        db.get_ref(),
                        message.conversation_id.unwrap_or_default(),
                        assignment.assigned_to,
                        None,
                        "auto",
                        sid,
                    )
                    .await;
                }
                Ok(None) => {
                    info!(
                        "[Auto-Assignment] [Text] ⚠️ No available team members found for auto-assignment of conversation {} (store: {})",
                        message.conversation_id.unwrap_or_default(), sid
                    );
                }
                Err(e) => {
                    warn!(
                        "[Auto-Assignment] [Text] ❌ Failed to auto-assign conversation {} to store {}: {}",
                        message.conversation_id.unwrap_or_default(), sid, e
                    );
                }
            }
        }
    } else {
        info!(
            "[Auto-Assignment] [Text] Message {} is not a store conversation (no store_id), skipping auto-assignment",
            message.id
        );
    }

    // Send WebSocket notification to recipient
    let recipient_id_str = recipient_id.to_string();
    info!(
        "Sending chat message notification: sender={}, recipient={}, message_id={}",
        user_id, recipient_id_str, message.id
    );

    let reply_to_json = message
        .reply_to
        .as_ref()
        .map(|r| serde_json::to_value(r).unwrap_or(serde_json::Value::Null));
    let ws_message = WsOutgoingMessage::ChatMessageReceived {
        message_id: message.id.to_string(),
        conversation_id: message.conversation_id.or(message.group_conversation_id).unwrap_or_default().to_string(),
        sender_id: message.sender_id.to_string(),
        sender_name: message.sender_name.clone(),
        sender_full_name: message.sender_full_name.clone(),
        sender_profile_image_url: message.sender_profile_image_url.clone(),
        message_text: message.message_text.clone(),
        message_type: message.message_type.clone(),
        file_name: message.file_name.clone(),
        file_url: message.file_url.clone(),
        thumbnail_url: message.thumbnail_url.clone(),
        mime_type: message.mime_type.clone(),
        file_size: message.file_size,
        file_duration: message.file_duration,
        reply_to: reply_to_json,
        is_forwarded: Some(message.is_forwarded),
        created_at: message.created_at.to_rfc3339(),
        amount: None,
        payment_request_id: None,
        money_status: None,
        custom_event_type: None,
        custom_payload: None,
    };

    send_chat_message_notification(user_map.get_ref(), &recipient_id_str, ws_message);

    // Create Firebase notification for chat message (non-blocking)
    create_chat_notification(
        db.get_ref(),
        redis.get_ref(),
        config.get_ref(),
        recipient_id,
        message.sender_name.clone(),
        message.sender_full_name.clone(),
        &message.message_type,
        message.message_text.clone(),
        message.conversation_id.unwrap_or_default(),
        message.id,
        store_id,
    )
    .await;

    Ok(HttpResponse::Ok().json(ApiResponse::success(message, "Message sent successfully")))
}

/// Maximum number of recipients per broadcast (MVP limit)
const BROADCAST_MAX_RECIPIENTS: usize = 50;

/// POST /v1/chat/broadcast - broadcast a text message to multiple recipients (store owners/team only)
pub async fn broadcast_message(
    req: HttpRequest,
    db: web::Data<DbPool>,
    redis: web::Data<RedisClient>,
    config: web::Data<Config>,
    user_map: web::Data<UserConnMap>,
    assignment_service: web::Data<Arc<ChatAssignmentService>>,
    body: web::Json<SendBroadcastRequest>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let req_body = body.into_inner();

    // Validate recipient_ids
    if req_body.recipient_ids.is_empty() {
        return Err(AppError::BadRequestError(
            "recipient_ids must not be empty".to_string(),
        ));
    }
    if req_body.recipient_ids.len() > BROADCAST_MAX_RECIPIENTS {
        return Err(AppError::BadRequestError(format!(
            "recipient_ids cannot exceed {} recipients",
            BROADCAST_MAX_RECIPIENTS
        )));
    }

    // Verify user is store owner or team member
    let can_broadcast = sqlx::query_scalar::<_, bool>(
        r#"
        SELECT EXISTS(
            SELECT 1 FROM stores WHERE id = $1 AND owner_id = $2 AND status = 'active'
            UNION
            SELECT 1 FROM store_team_members WHERE store_id = $1 AND user_id = $2 AND status = 'active'
        )
        "#,
    )
    .bind(req_body.store_id)
    .bind(user_id)
    .fetch_one(db.get_ref())
    .await
    .map_err(|e| AppError::DatabaseError(e.to_string()))?;

    if !can_broadcast {
        return Err(AppError::ForbiddenError(
            "Only store owner or team members can broadcast".to_string(),
        ));
    }

    // Deduplicate and exclude self
    let requested_count = req_body.recipient_ids.len();
    let mut seen = HashSet::new();
    let recipient_ids: Vec<Uuid> = req_body
        .recipient_ids
        .into_iter()
        .filter(|id| *id != user_id && seen.insert(*id))
        .collect();
    let excluded_count = requested_count.saturating_sub(recipient_ids.len());
    if excluded_count > 0 {
        info!(
            "Broadcast: excluded {} recipient(s) (self or duplicates) from {} requested",
            excluded_count, requested_count
        );
    }

    if recipient_ids.is_empty() {
        return Err(AppError::BadRequestError(
            "No valid recipients (excluding self)".to_string(),
        ));
    }

    info!(
        "Broadcast: sending to {} recipient(s): {:?}",
        recipient_ids.len(),
        recipient_ids
            .iter()
            .map(Uuid::to_string)
            .collect::<Vec<_>>()
    );

    let chat_service = ChatService::new(db.get_ref().clone());
    let mut sent_count = 0u32;
    let total_count = recipient_ids.len();
    let mut results = Vec::with_capacity(total_count);

    for recipient_id in &recipient_ids {
        let send_req = SendMessageRequest {
            conversation_id: None,
            group_conversation_id: None,
            recipient_id: Some(*recipient_id),
            store_id: Some(req_body.store_id),
            keyword_id: None,
            store_category_id: None,
            message_type: Some(crate::models::chat::MessageType::Text.as_str().to_string()),
            cart: None,
            custom_event_type: None,
            custom_payload: None,
            message_text: req_body.message_text.clone(),
        };

        // Use send_text_message_with_source so we get/create the RECIPIENT's conversation with the store,
        // not the sender's. For store-to-user broadcast: participant1=customer, participant2=store owner.
        match chat_service
            .send_text_message_with_source(
                user_id,
                &send_req,
                ConversationSource::StoreDirect,
                None,
            )
            .await
        {
            Ok(message) => {
                sent_count += 1;

                // Auto-assign conversation if store conversation and not already assigned
                let sid = req_body.store_id;
                let has_assignment = sqlx::query_scalar::<_, bool>(
                    "SELECT EXISTS(SELECT 1 FROM chat_assignments WHERE conversation_id = $1 AND status = 'active')",
                )
                .bind(message.conversation_id.unwrap_or_default())
                .fetch_one(db.get_ref())
                .await
                .unwrap_or(false);

                if !has_assignment {
                    let _ = assignment_service
                        .auto_assign_conversation(message.conversation_id.unwrap_or_default(), sid)
                        .await;
                }

                // Send WebSocket notification
                let recipient_id_str = recipient_id.to_string();
                let reply_to_json = message
                    .reply_to
                    .as_ref()
                    .map(|r| serde_json::to_value(r).unwrap_or(serde_json::Value::Null));
                let ws_message = WsOutgoingMessage::ChatMessageReceived {
                    message_id: message.id.to_string(),
                    conversation_id: message.conversation_id.or(message.group_conversation_id).unwrap_or_default().to_string(),
                    sender_id: message.sender_id.to_string(),
                    sender_name: message.sender_name.clone(),
                    sender_full_name: message.sender_full_name.clone(),
                    sender_profile_image_url: message.sender_profile_image_url.clone(),
                    message_text: message.message_text.clone(),
                    message_type: message.message_type.clone(),
                    file_name: message.file_name.clone(),
                    file_url: message.file_url.clone(),
                    thumbnail_url: message.thumbnail_url.clone(),
                    mime_type: message.mime_type.clone(),
                    file_size: message.file_size,
                    file_duration: message.file_duration,
                    reply_to: reply_to_json,
                    is_forwarded: Some(message.is_forwarded),
                    created_at: message.created_at.to_rfc3339(),
                    amount: None,
                    payment_request_id: None,
                    money_status: None,
                    custom_event_type: None,
                    custom_payload: None,
                };
                send_chat_message_notification(user_map.get_ref(), &recipient_id_str, ws_message);

                // Create Firebase notification
                create_chat_notification(
                    db.get_ref(),
                    redis.get_ref(),
                    config.get_ref(),
                    *recipient_id,
                    message.sender_name.clone(),
                    message.sender_full_name.clone(),
                    &message.message_type,
                    message.message_text.clone(),
                    message.conversation_id.unwrap_or_default(),
                    message.id,
                    Some(req_body.store_id),
                )
                .await;

                results.push(serde_json::json!({
                    "recipient_id": recipient_id,
                    "message_id": message.id,
                    "conversation_id": message.conversation_id.unwrap_or_default(),
                }));
            }
            Err(e) => {
                warn!("Broadcast failed for recipient {}: {}", recipient_id, e);
                results.push(serde_json::json!({
                    "recipient_id": recipient_id,
                    "error": e.to_string(),
                }));
            }
        }
    }

    info!(
        "Broadcast completed: {} sent of {} recipients (store {})",
        sent_count,
        recipient_ids.len(),
        req_body.store_id
    );

    let failed_count = total_count.saturating_sub(sent_count as usize);
    let success_msg = format!("Broadcast sent to {} recipient(s)", sent_count);
    Ok(HttpResponse::Ok().json(ApiResponse::success(
        serde_json::json!({
            "sent_count": sent_count,
            "total_recipients": total_count,
            "requested_count": requested_count,
            "excluded_count": excluded_count,
            "failed_count": failed_count,
            "results": results,
        }),
        &success_msg,
    )))
}

/// GET /v1/chat/broadcast/recipients - list customers who purchased from store (for broadcast UI)
pub async fn get_broadcast_recipients(
    req: HttpRequest,
    db: web::Data<DbPool>,
    query: web::Query<std::collections::HashMap<String, String>>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let store_id_str = query.get("store_id").ok_or_else(|| {
        AppError::BadRequestError("store_id query parameter required".to_string())
    })?;
    let store_id = Uuid::parse_str(store_id_str)
        .map_err(|_| AppError::BadRequestError("Invalid store_id".to_string()))?;

    // Verify user is store owner or team member
    let can_broadcast = sqlx::query_scalar::<_, bool>(
        r#"
        SELECT EXISTS(
            SELECT 1 FROM stores WHERE id = $1 AND owner_id = $2 AND status = 'active'
            UNION
            SELECT 1 FROM store_team_members WHERE store_id = $1 AND user_id = $2 AND status = 'active'
        )
        "#,
    )
    .bind(store_id)
    .bind(user_id)
    .fetch_one(db.get_ref())
    .await
    .map_err(|e| AppError::DatabaseError(e.to_string()))?;

    if !can_broadcast {
        return Err(AppError::ForbiddenError(
            "Only store owner or team members can view broadcast recipients".to_string(),
        ));
    }

    // Get distinct user_ids from orders (customers who bought from this store)
    // COMMENTED OUT FOR TESTING - use conversations-based query to get users who have chatted with store
    // let rows = sqlx::query(
    //     r#"
    //     SELECT DISTINCT o.user_id, u.first_name, u.last_name
    //     FROM orders o
    //     JOIN users u ON u.id = o.user_id
    //     WHERE o.store_id = $1
    //     ORDER BY o.user_id
    //     LIMIT 500
    //     "#,
    // )
    // .bind(store_id)
    // .fetch_all(db.get_ref())
    // .await
    // .map_err(|e| AppError::DatabaseError(e.to_string()))?;

    // Temporary: get users from conversations with this store (for testing broadcast)
    let rows = sqlx::query(
        r#"
        SELECT DISTINCT c.participant1_id AS user_id, u.first_name, u.last_name
        FROM conversations c
        JOIN users u ON u.id = c.participant1_id
        WHERE c.store_id = $1
        ORDER BY c.participant1_id
        LIMIT 500
        "#,
    )
    .bind(store_id)
    .fetch_all(db.get_ref())
    .await
    .map_err(|e| AppError::DatabaseError(e.to_string()))?;

    let recipients: Vec<serde_json::Value> = rows
        .iter()
        .map(|row| {
            let user_id: Uuid = row.get("user_id");
            let first_name: Option<String> = row.try_get("first_name").unwrap_or(None);
            let last_name: Option<String> = row.try_get("last_name").unwrap_or(None);
            serde_json::json!({
                "user_id": user_id,
                "first_name": first_name,
                "last_name": last_name,
            })
        })
        .collect();

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        serde_json::json!({
            "recipients": recipients,
            "count": recipients.len(),
        }),
        "Broadcast recipients retrieved",
    )))
}

/// GET /v1/chat/conversations - list user's conversations
pub async fn get_conversations(
    req: HttpRequest,
    db: web::Data<DbPool>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let chat_service = ChatService::new(db.get_ref().clone());

    let conversations = chat_service.get_user_conversations(user_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        conversations,
        "Conversations retrieved successfully",
    )))
}

/// GET /v1/chat/conversations/{conversation_id} - get a single conversation (basic info)
pub async fn get_conversation(
    req: HttpRequest,
    db: web::Data<DbPool>,
    group_service: web::Data<GroupChatService>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let conversation_id = path.into_inner();
    let chat_service = ChatService::new(db.get_ref().clone());

    // Group conversations have NULL participant columns; return the group DTO instead.
    if group_service.is_group_conversation(conversation_id).await? {
        let group = group_service
            .get_group_conversation(conversation_id, user_id)
            .await?;
        return Ok(HttpResponse::Ok().json(ApiResponse::success(
            group,
            "Conversation retrieved successfully",
        )));
    }

    let conv = chat_service
        .get_conversation_with_room_for_user(user_id, conversation_id)
        .await?;

    let mut dto = crate::models::chat::ConversationDto::from(conv.clone());

    // Determine the other participant
    let other_id = if conv.participant1_id == user_id {
        conv.participant2_id
    } else {
        conv.participant1_id
    };
    dto.other_participant_id = other_id;

    // If conversation has a store_id, check if current user owns the store
    if let Some(store_id) = conv.store_id {
        // Check if current user is the store owner
        let is_store_owner = sqlx::query_scalar::<_, bool>(
            r#"
            SELECT EXISTS(
                SELECT 1 FROM stores 
                WHERE id = $1 AND owner_id = $2 AND status = 'active'
            )
            "#,
        )
        .bind(store_id)
        .bind(user_id)
        .fetch_one(db.get_ref())
        .await
        .unwrap_or(false);

        if is_store_owner {
            // Store owner sees: User info + Store name (to know which store)
            if let Ok(Some(row)) = sqlx::query(
                r#"
                SELECT first_name, last_name, profile_image_id
                FROM users
                WHERE id = $1
                "#,
            )
            .bind(other_id)
            .fetch_optional(db.get_ref())
            .await
            {
                let first_name: Option<String> = row.try_get("first_name").unwrap_or(None);
                let last_name: Option<String> = row.try_get("last_name").unwrap_or(None);
                let profile_image_id: Option<String> =
                    row.try_get("profile_image_id").unwrap_or(None);

                let full_name = match (&first_name, &last_name) {
                    (Some(f), Some(l)) => Some(format!("{} {}", f, l)),
                    (Some(f), None) => Some(f.clone()),
                    (None, Some(l)) => Some(l.clone()),
                    (None, None) => None,
                };

                dto.other_participant_name = first_name.or_else(|| last_name);
                dto.other_participant_full_name = full_name;

                if let Some(image_id) = profile_image_id {
                    let cloudflare_service = CloudflareService::new(Config::from_env());
                    dto.other_participant_profile_image_url =
                        Some(cloudflare_service.get_image_url(&image_id));
                }
            }
            // Also include store name for context (which store this conversation is about)
            if let Ok(Some(store_name)) = sqlx::query_scalar::<_, String>(
                r#"
                SELECT name FROM stores WHERE id = $1 AND status = 'active'
                "#,
            )
            .bind(store_id)
            .fetch_optional(db.get_ref())
            .await
            {
                dto.store_name = Some(store_name);
            }
        } else {
            // Regular user chatting with store sees: Store information
            if let Ok(Some((store_name, logo_image_id))) =
                sqlx::query_as::<_, (String, Option<String>)>(
                    r#"
                SELECT name, logo_image_id
                FROM stores
                WHERE id = $1 AND status = 'active'
                "#,
                )
                .bind(store_id)
                .fetch_optional(db.get_ref())
                .await
            {
                dto.store_name = Some(store_name.clone());
                dto.other_participant_name = Some(store_name.clone());
                dto.other_participant_full_name = Some(store_name);

                if let Some(image_id) = logo_image_id {
                    let cloudflare_service = CloudflareService::new(Config::from_env());
                    let logo_url = cloudflare_service.get_image_url(&image_id);
                    dto.store_logo_url = Some(logo_url.clone());
                    dto.other_participant_profile_image_url = Some(logo_url);
                }
            }
        }
    } else {
        // No store_id - fetch user information
        if let Ok(Some(row)) = sqlx::query(
            r#"
            SELECT first_name, last_name, profile_image_id
            FROM users
            WHERE id = $1
            "#,
        )
        .bind(other_id)
        .fetch_optional(db.get_ref())
        .await
        {
            let first_name: Option<String> = row.try_get("first_name").unwrap_or(None);
            let last_name: Option<String> = row.try_get("last_name").unwrap_or(None);
            let profile_image_id: Option<String> = row.try_get("profile_image_id").unwrap_or(None);

            let full_name = match (&first_name, &last_name) {
                (Some(f), Some(l)) => Some(format!("{} {}", f, l)),
                (Some(f), None) => Some(f.clone()),
                (None, Some(l)) => Some(l.clone()),
                (None, None) => None,
            };

            dto.other_participant_name = first_name.or_else(|| last_name);
            dto.other_participant_full_name = full_name;

            if let Some(image_id) = profile_image_id {
                let cloudflare_service = CloudflareService::new(Config::from_env());
                dto.other_participant_profile_image_url =
                    Some(cloudflare_service.get_image_url(&image_id));
            }
        }
    }

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        dto,
        "Conversation retrieved successfully",
    )))
}

/// GET /v1/chat/conversations/{conversation_id}/messages - list messages for a conversation
pub async fn get_messages(
    req: HttpRequest,
    db: web::Data<DbPool>,
    path: web::Path<Uuid>,
    query: web::Query<std::collections::HashMap<String, String>>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let conversation_id = path.into_inner();

    let limit = query
        .get("limit")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(50)
        .min(100)
        .max(1);
    let offset = query
        .get("offset")
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0)
        .max(0);

    let chat_service = ChatService::new(db.get_ref().clone());
    let messages = chat_service
        .get_messages(user_id, conversation_id, limit as i64, offset as i64)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        messages,
        "Messages retrieved successfully",
    )))
}

/// POST /v1/chat/conversations/{conversation_id}/read - mark messages as read
pub async fn mark_messages_read(
    req: HttpRequest,
    db: web::Data<DbPool>,
    user_map: web::Data<UserConnMap>,
    path: web::Path<Uuid>,
    body: Option<web::Json<MarkMessagesReadRequest>>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let conversation_id = path.into_inner();

    // Get message_ids from body, default to empty vec if body is missing
    let message_ids = body.map(|b| b.into_inner().message_ids).unwrap_or_default();

    let chat_service = ChatService::new(db.get_ref().clone());
    let affected_messages = chat_service
        .mark_messages_as_read(user_id, conversation_id, &message_ids)
        .await?;

    // Send WebSocket notifications to message senders
    if !affected_messages.is_empty() {
        use std::collections::HashMap;

        // Group messages by sender to send one notification per sender
        let mut messages_by_sender: HashMap<Uuid, Vec<Uuid>> = HashMap::new();
        for (message_id, sender_id) in affected_messages {
            messages_by_sender
                .entry(sender_id)
                .or_insert_with(Vec::new)
                .push(message_id);
        }

        // Send notification to each sender
        let timestamp = chrono::Utc::now().to_rfc3339();
        for (sender_id, msg_ids) in messages_by_sender {
            let sender_id_str = sender_id.to_string();
            let ws_message = WsOutgoingMessage::MessagesRead {
                conversation_id: conversation_id.to_string(),
                message_ids: msg_ids.iter().map(|id| id.to_string()).collect(),
                read_by: user_id.to_string(),
                timestamp: timestamp.clone(),
            };

            info!(
                "Sending read receipt notification: conversation={}, sender={}, read_by={}, message_count={}",
                conversation_id, sender_id_str, user_id, msg_ids.len()
            );

            send_chat_message_notification(user_map.get_ref(), &sender_id_str, ws_message);
        }
    }

    Ok(HttpResponse::Ok().json(ApiResponse::<()>::message_only("Messages marked as read")))
}

/// GET /v1/chat/conversations/{conversation_id}/livekit-token - get LiveKit token and room name
pub async fn get_conversation_livekit_token(
    req: HttpRequest,
    db: web::Data<DbPool>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let conversation_id = path.into_inner();

    let chat_service = ChatService::new(db.get_ref().clone());
    let conversation = chat_service
        .get_conversation_with_room_for_user(user_id, conversation_id)
        .await?;

    let room_name = conversation
        .room_name
        .unwrap_or_else(|| format!("chat-{}", conversation.id));

    let api_key = env::var("LIVEKIT_API_KEY").unwrap_or_else(|_| "devkey".to_string());
    let api_secret = env::var("LIVEKIT_API_SECRET").unwrap_or_else(|_| "devsecret".to_string());
    let ttl_secs: Option<u64> = env::var("LIVEKIT_CHAT_TOKEN_TTL")
        .ok()
        .and_then(|v| v.parse().ok())
        .or_else(|| {
            env::var("LIVEKIT_ROOM_TTL_SECS")
                .ok()
                .and_then(|v| v.parse().ok())
        });

    let token = LiveKitTokenService::create_token_with_grants(
        &api_key,
        &api_secret,
        &user_id.to_string(),
        &room_name,
        VideoGrants {
            room_join: true,
            room: room_name.clone(),
            can_publish_data: true, // Allow publishing data messages (chat)
            ..Default::default()
        },
        ttl_secs,
    )?;

    let server_url = env::var("LIVEKIT_SERVER_URL")
        .or_else(|_| env::var("LIVEKIT_API_URL"))
        .unwrap_or_else(|_| "wss://kudicall-3r6swjf5.livekit.cloud".to_string());

    let payload = serde_json::json!({
        "token": token,
        "room_name": room_name,
        "server_url": server_url,
    });

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        payload,
        "LiveKit token generated successfully",
    )))
}

/// POST /v1/chat/messages/audio - send an audio message (creates conversation if needed)
pub async fn send_audio_message(
    req: HttpRequest,
    db: web::Data<DbPool>,
    redis: web::Data<RedisClient>,
    config: web::Data<Config>,
    user_map: web::Data<UserConnMap>,
    assignment_service: web::Data<Arc<ChatAssignmentService>>,
    body: web::Json<SendAudioMessageRequest>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let chat_service = ChatService::new(db.get_ref().clone());
    let mut request = body.into_inner();

    // Store the original store_id before resolving
    let store_id = request.store_id;

    // Auto-resolve store_id to owner_id if store_id is provided and recipient_id is not
    let recipient_id = match (request.recipient_id, request.store_id) {
        (Some(rid), _) => {
            // recipient_id explicitly provided, use it
            rid
        }
        (None, Some(sid)) => {
            // store_id provided but no recipient_id - resolve to owner
            info!("Resolving store_id {} to owner_id for audio message", sid);
            match get_store_owner_id_from_uuid(db.get_ref(), sid).await {
                Ok(owner_id) => {
                    info!("Resolved store_id {} to owner_id {}", sid, owner_id);
                    owner_id
                }
                Err(e) => {
                    error!("Failed to resolve store_id {}: {}", sid, e);
                    return Err(e);
                }
            }
        }
        (None, None) => {
            return Err(AppError::BadRequestError(
                "Either recipient_id or store_id must be provided".to_string(),
            ));
        }
    };

    // Update request with resolved recipient_id
    request.recipient_id = Some(recipient_id);

    let message = chat_service.send_audio_message(user_id, &request).await?;

    // Auto-assign conversation if it's a store conversation and not already assigned
    if let Some(sid) = store_id {
        info!(
            "[Auto-Assignment] [Audio] Checking conversation {} for store {}",
            message.conversation_id.unwrap_or_default(), sid
        );

        // Check if conversation already has an assignment
        let has_assignment = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM chat_assignments WHERE conversation_id = $1 AND status = 'active')"
        )
        .bind(message.conversation_id.unwrap_or_default())
        .fetch_one(db.get_ref())
        .await
        .unwrap_or(false);

        if has_assignment {
            info!(
                "[Auto-Assignment] [Audio] Conversation {} already has an active assignment, skipping auto-assignment",
                message.conversation_id.unwrap_or_default()
            );
        } else {
            info!(
                "[Auto-Assignment] [Audio] Conversation {} has no assignment, attempting auto-assignment to store {}",
                message.conversation_id.unwrap_or_default(), sid
            );

            // Only auto-assign if no assignment exists
            match assignment_service
                .auto_assign_conversation(message.conversation_id.unwrap_or_default(), sid)
                .await
            {
                Ok(Some(assignment)) => {
                    // Fetch team member name for detailed logging
                    let team_member_name = sqlx::query_scalar::<_, String>(
                        "SELECT COALESCE(first_name || ' ' || last_name, first_name, email, 'Unknown') 
                         FROM users WHERE id = $1"
                    )
                    .bind(assignment.assigned_to)
                    .fetch_optional(db.get_ref())
                    .await
                    .unwrap_or_else(|_| None)
                    .unwrap_or_else(|| "Unknown".to_string());

                    info!(
                        "[Auto-Assignment] [Audio] ✅ Successfully auto-assigned conversation {} to team member: {} (ID: {}, assignment_id: {})",
                        message.conversation_id.unwrap_or_default(),
                        team_member_name,
                        assignment.assigned_to,
                        assignment.id
                    );
                    // Notify the assigned team member via WebSocket
                    broadcast_chat_assigned(
                        user_map.get_ref(),
                        db.get_ref(),
                        message.conversation_id.unwrap_or_default(),
                        assignment.assigned_to,
                        None,
                        "auto",
                        sid,
                    )
                    .await;
                }
                Ok(None) => {
                    info!(
                        "[Auto-Assignment] [Audio] ⚠️ No available team members found for auto-assignment of conversation {} (store: {})",
                        message.conversation_id.unwrap_or_default(), sid
                    );
                }
                Err(e) => {
                    warn!(
                        "[Auto-Assignment] [Audio] ❌ Failed to auto-assign conversation {} to store {}: {}",
                        message.conversation_id.unwrap_or_default(), sid, e
                    );
                }
            }
        }
    } else {
        info!(
            "[Auto-Assignment] [Audio] Message {} is not a store conversation (no store_id), skipping auto-assignment",
            message.id
        );
    }

    // Send WebSocket notification to recipient
    let recipient_id_str = recipient_id.to_string();
    info!(
        "Sending audio message notification: sender={}, recipient={}, message_id={}",
        user_id, recipient_id_str, message.id
    );

    let reply_to_json = message
        .reply_to
        .as_ref()
        .map(|r| serde_json::to_value(r).unwrap_or(serde_json::Value::Null));
    let ws_message = WsOutgoingMessage::ChatMessageReceived {
        message_id: message.id.to_string(),
        conversation_id: message.conversation_id.or(message.group_conversation_id).unwrap_or_default().to_string(),
        sender_id: message.sender_id.to_string(),
        sender_name: message.sender_name.clone(),
        sender_full_name: message.sender_full_name.clone(),
        sender_profile_image_url: message.sender_profile_image_url.clone(),
        message_text: None, // Audio messages don't have text
        message_type: message.message_type.clone(),
        file_name: message.file_name.clone(),
        file_url: message.file_url.clone(),
        thumbnail_url: message.thumbnail_url.clone(),
        mime_type: message.mime_type.clone(),
        file_size: message.file_size,
        file_duration: message.file_duration,
        reply_to: reply_to_json,
        is_forwarded: Some(message.is_forwarded),
        created_at: message.created_at.to_rfc3339(),
        amount: None,
        payment_request_id: None,
        money_status: None,
        custom_event_type: None,
        custom_payload: None,
    };

    send_chat_message_notification(user_map.get_ref(), &recipient_id_str, ws_message);

    // Create Firebase notification for chat message (non-blocking)
    create_chat_notification(
        db.get_ref(),
        redis.get_ref(),
        config.get_ref(),
        recipient_id,
        message.sender_name.clone(),
        message.sender_full_name.clone(),
        &message.message_type,
        None, // Audio messages don't have text
        message.conversation_id.unwrap_or_default(),
        message.id,
        store_id,
    )
    .await;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        message,
        "Audio message sent successfully",
    )))
}

/// POST /v1/chat/messages/file - send a file message (image, video, document, etc.) (creates conversation if needed)
pub async fn send_file_message(
    req: HttpRequest,
    db: web::Data<DbPool>,
    redis: web::Data<RedisClient>,
    config: web::Data<Config>,
    user_map: web::Data<UserConnMap>,
    assignment_service: web::Data<Arc<ChatAssignmentService>>,
    body: web::Json<SendFileMessageRequest>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let chat_service = ChatService::new(db.get_ref().clone());
    let mut request = body.into_inner();

    // Store the original store_id before resolving
    let store_id = request.store_id;

    // Auto-resolve store_id to owner_id if store_id is provided and recipient_id is not
    let recipient_id = match (request.recipient_id, request.store_id) {
        (Some(rid), _) => {
            // recipient_id explicitly provided, use it
            rid
        }
        (None, Some(sid)) => {
            // store_id provided but no recipient_id - resolve to owner
            info!("Resolving store_id {} to owner_id for file message", sid);
            match get_store_owner_id_from_uuid(db.get_ref(), sid).await {
                Ok(owner_id) => {
                    info!("Resolved store_id {} to owner_id {}", sid, owner_id);
                    owner_id
                }
                Err(e) => {
                    error!("Failed to resolve store_id {}: {}", sid, e);
                    return Err(e);
                }
            }
        }
        (None, None) => {
            return Err(AppError::BadRequestError(
                "Either recipient_id or store_id must be provided".to_string(),
            ));
        }
    };

    // Update request with resolved recipient_id
    request.recipient_id = Some(recipient_id);

    let message = chat_service.send_file_message(user_id, &request).await?;

    // Auto-assign conversation if it's a store conversation and not already assigned
    if let Some(sid) = store_id {
        info!(
            "[Auto-Assignment] [File] Checking conversation {} for store {}",
            message.conversation_id.unwrap_or_default(), sid
        );

        // Check if conversation already has an assignment
        let has_assignment = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM chat_assignments WHERE conversation_id = $1 AND status = 'active')"
        )
        .bind(message.conversation_id.unwrap_or_default())
        .fetch_one(db.get_ref())
        .await
        .unwrap_or(false);

        if has_assignment {
            info!(
                "[Auto-Assignment] [File] Conversation {} already has an active assignment, skipping auto-assignment",
                message.conversation_id.unwrap_or_default()
            );
        } else {
            info!(
                "[Auto-Assignment] [File] Conversation {} has no assignment, attempting auto-assignment to store {}",
                message.conversation_id.unwrap_or_default(), sid
            );

            // Only auto-assign if no assignment exists
            match assignment_service
                .auto_assign_conversation(message.conversation_id.unwrap_or_default(), sid)
                .await
            {
                Ok(Some(assignment)) => {
                    // Fetch team member name for detailed logging
                    let team_member_name = sqlx::query_scalar::<_, String>(
                        "SELECT COALESCE(first_name || ' ' || last_name, first_name, email, 'Unknown') 
                         FROM users WHERE id = $1"
                    )
                    .bind(assignment.assigned_to)
                    .fetch_optional(db.get_ref())
                    .await
                    .unwrap_or_else(|_| None)
                    .unwrap_or_else(|| "Unknown".to_string());

                    info!(
                        "[Auto-Assignment] [File] ✅ Successfully auto-assigned conversation {} to team member: {} (ID: {}, assignment_id: {})",
                        message.conversation_id.unwrap_or_default(),
                        team_member_name,
                        assignment.assigned_to,
                        assignment.id
                    );
                    // Notify the assigned team member via WebSocket
                    broadcast_chat_assigned(
                        user_map.get_ref(),
                        db.get_ref(),
                        message.conversation_id.unwrap_or_default(),
                        assignment.assigned_to,
                        None,
                        "auto",
                        sid,
                    )
                    .await;
                }
                Ok(None) => {
                    info!(
                        "[Auto-Assignment] [File] ⚠️ No available team members found for auto-assignment of conversation {} (store: {})",
                        message.conversation_id.unwrap_or_default(), sid
                    );
                }
                Err(e) => {
                    warn!(
                        "[Auto-Assignment] [File] ❌ Failed to auto-assign conversation {} to store {}: {}",
                        message.conversation_id.unwrap_or_default(), sid, e
                    );
                }
            }
        }
    } else {
        info!(
            "[Auto-Assignment] [File] Message {} is not a store conversation (no store_id), skipping auto-assignment",
            message.id
        );
    }

    // Send WebSocket notification to recipient
    let recipient_id_str = recipient_id.to_string();
    info!(
        "Sending file message notification: sender={}, recipient={}, message_id={}",
        user_id, recipient_id_str, message.id
    );

    let reply_to_json = message
        .reply_to
        .as_ref()
        .map(|r| serde_json::to_value(r).unwrap_or(serde_json::Value::Null));
    let ws_message = WsOutgoingMessage::ChatMessageReceived {
        message_id: message.id.to_string(),
        conversation_id: message.conversation_id.or(message.group_conversation_id).unwrap_or_default().to_string(),
        sender_id: message.sender_id.to_string(),
        sender_name: message.sender_name.clone(),
        sender_full_name: message.sender_full_name.clone(),
        sender_profile_image_url: message.sender_profile_image_url.clone(),
        message_text: None, // File messages don't have text
        message_type: message.message_type.clone(),
        file_name: message.file_name.clone(),
        file_url: message.file_url.clone(),
        thumbnail_url: message.thumbnail_url.clone(),
        mime_type: message.mime_type.clone(),
        file_size: message.file_size,
        file_duration: message.file_duration,
        reply_to: reply_to_json,
        is_forwarded: Some(message.is_forwarded),
        created_at: message.created_at.to_rfc3339(),
        amount: None,
        payment_request_id: None,
        money_status: None,
        custom_event_type: None,
        custom_payload: None,
    };

    send_chat_message_notification(user_map.get_ref(), &recipient_id_str, ws_message);

    // Create Firebase notification for chat message (non-blocking)
    create_chat_notification(
        db.get_ref(),
        redis.get_ref(),
        config.get_ref(),
        recipient_id,
        message.sender_name.clone(),
        message.sender_full_name.clone(),
        &message.message_type,
        None, // File messages don't have text
        message.conversation_id.unwrap_or_default(),
        message.id,
        store_id,
    )
    .await;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        message,
        "File message sent successfully",
    )))
}

/// POST /v1/chat/upload/file - Upload a file for chat (images, videos, documents, etc.)
pub async fn upload_chat_file(
    req: HttpRequest,
    db: web::Data<DbPool>,
    config: web::Data<Config>,
    mut payload: Multipart,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let cloudflare_service = CloudflareService::new(config.get_ref().clone());

    // Process multipart form data
    let mut filename = String::new();
    let mut content_type = String::new();
    let mut file_data = BytesMut::new();

    // Read the file from multipart payload
    while let Ok(Some(mut field)) = payload.try_next().await {
        let content_disposition = field
            .content_disposition()
            .ok_or_else(|| AppError::ValidationError("Missing content disposition".to_string()))?;

        let field_name = content_disposition
            .get_name()
            .ok_or_else(|| AppError::ValidationError("Missing field name".to_string()))?;

        if field_name == "file" {
            filename = content_disposition
                .get_filename()
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("chat_file_{}.bin", uuid::Uuid::new_v4()));

            content_type = field
                .content_type()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "application/octet-stream".to_string());

            // Read file content chunk by chunk
            while let Some(chunk) = field.try_next().await? {
                file_data.extend_from_slice(&chunk);

                // Check size limit (50MB for chat files)
                if file_data.len() > 50_000_000 {
                    return Err(AppError::ValidationError(
                        "File too large (max 50MB)".to_string(),
                    ));
                }
            }
        }
    }

    if file_data.is_empty() {
        return Err(AppError::ValidationError("No file provided".to_string()));
    }

    let file_size = file_data.len();
    info!(
        "Uploading chat file: {} ({} bytes, type: {})",
        filename, file_size, content_type
    );

    // Determine file type and upload accordingly
    let (file_url, image_id) = if content_type.starts_with("image/") {
        // Upload images to Cloudflare Images API
        let mut metadata = serde_json::Map::new();
        metadata.insert(
            "user_id".to_string(),
            serde_json::Value::String(user_id.to_string()),
        );
        metadata.insert(
            "purpose".to_string(),
            serde_json::Value::String("chat".to_string()),
        );

        let result = cloudflare_service
            .upload_image_with_retry(
                &filename,
                file_data.freeze(),
                &content_type,
                ImageOwnerType::User,
                ImageType::Product, // Using Product as closest match
                Some(serde_json::Value::Object(metadata)),
                3, // max_retries
            )
            .await?;

        let url = cloudflare_service.get_image_url(&result.id);
        (url, Some(result.id))
    } else {
        // Upload non-image files (audio, video, documents) to R2
        let url = cloudflare_service
            .upload_to_r2(&filename, file_data.freeze(), &content_type)
            .await?;
        (url, None)
    };

    let mut body = serde_json::json!({
        "file_url": file_url,
        "file_name": filename,
        "file_size": file_size,
        "mime_type": content_type,
    });
    if let Some(id) = image_id {
        body["image_id"] = serde_json::Value::String(id);
    }

    Ok(HttpResponse::Ok().json(ApiResponse::success(body, "File uploaded successfully")))
}

/// POST /v1/chat/upload/audio - Upload an audio file for chat
pub async fn upload_chat_audio(
    req: HttpRequest,
    db: web::Data<DbPool>,
    config: web::Data<Config>,
    mut payload: Multipart,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;

    // Process multipart form data
    let mut filename = String::new();
    let mut content_type = String::new();
    let mut audio_data = BytesMut::new();

    // Read the audio file from multipart payload
    while let Ok(Some(mut field)) = payload.try_next().await {
        let content_disposition = field
            .content_disposition()
            .ok_or_else(|| AppError::ValidationError("Missing content disposition".to_string()))?;

        let field_name = content_disposition
            .get_name()
            .ok_or_else(|| AppError::ValidationError("Missing field name".to_string()))?;

        if field_name == "audio" {
            filename = content_disposition
                .get_filename()
                .map(|s| s.to_string())
                .unwrap_or_else(|| format!("chat_audio_{}.mp3", uuid::Uuid::new_v4()));

            content_type = field
                .content_type()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "audio/mpeg".to_string());

            // Read audio content chunk by chunk
            while let Some(chunk) = field.try_next().await? {
                audio_data.extend_from_slice(&chunk);

                // Check size limit (25MB for audio files)
                if audio_data.len() > 25_000_000 {
                    return Err(AppError::ValidationError(
                        "Audio file too large (max 25MB)".to_string(),
                    ));
                }
            }
        }
    }

    if audio_data.is_empty() {
        return Err(AppError::ValidationError(
            "No audio file provided".to_string(),
        ));
    }

    let audio_size = audio_data.len();
    info!(
        "Uploading chat audio: {} ({} bytes, type: {})",
        filename, audio_size, content_type
    );

    // Upload audio to Cloudflare R2
    let cloudflare_service = CloudflareService::new(config.get_ref().clone());
    let audio_url = cloudflare_service
        .upload_to_r2(&filename, audio_data.freeze(), &content_type)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        serde_json::json!({
            "file_url": audio_url,
            "file_name": filename,
            "file_size": audio_size,
            "mime_type": content_type,
        }),
        "Audio uploaded successfully",
    )))
}

/// POST /v1/chat/messages/reply - send a reply message
pub async fn send_reply_message(
    req: HttpRequest,
    db: web::Data<DbPool>,
    redis: web::Data<RedisClient>,
    config: web::Data<Config>,
    user_map: web::Data<UserConnMap>,
    assignment_service: web::Data<Arc<ChatAssignmentService>>,
    body: web::Json<SendReplyMessageRequest>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let chat_service = ChatService::new(db.get_ref().clone());
    let mut request = body.into_inner();

    // Store the original store_id before resolving
    let store_id = request.store_id;

    // Auto-resolve store_id to owner_id if store_id is provided and recipient_id is not
    let recipient_id = match (request.recipient_id, request.store_id) {
        (Some(rid), _) => rid,
        (None, Some(sid)) => {
            info!("Resolving store_id {} to owner_id for reply message", sid);
            match get_store_owner_id_from_uuid(db.get_ref(), sid).await {
                Ok(owner_id) => {
                    info!("Resolved store_id {} to owner_id {}", sid, owner_id);
                    owner_id
                }
                Err(e) => {
                    error!("Failed to resolve store_id {}: {}", sid, e);
                    return Err(e);
                }
            }
        }
        (None, None) => {
            return Err(AppError::BadRequestError(
                "Either recipient_id or store_id must be provided".to_string(),
            ));
        }
    };

    // Update request with resolved recipient_id
    request.recipient_id = Some(recipient_id);

    let message = chat_service.send_reply_message(user_id, &request).await?;

    // Auto-assign conversation if it's a store conversation and not already assigned
    if let Some(sid) = store_id {
        info!(
            "[Auto-Assignment] [Reply] Checking conversation {} for store {}",
            message.conversation_id.unwrap_or_default(), sid
        );

        // Check if conversation already has an assignment
        let has_assignment = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM chat_assignments WHERE conversation_id = $1 AND status = 'active')"
        )
        .bind(message.conversation_id.unwrap_or_default())
        .fetch_one(db.get_ref())
        .await
        .unwrap_or(false);

        if has_assignment {
            info!(
                "[Auto-Assignment] [Reply] Conversation {} already has an active assignment, skipping auto-assignment",
                message.conversation_id.unwrap_or_default()
            );
        } else {
            info!(
                "[Auto-Assignment] [Reply] Conversation {} has no assignment, attempting auto-assignment to store {}",
                message.conversation_id.unwrap_or_default(), sid
            );

            // Only auto-assign if no assignment exists
            match assignment_service
                .auto_assign_conversation(message.conversation_id.unwrap_or_default(), sid)
                .await
            {
                Ok(Some(assignment)) => {
                    // Fetch team member name for detailed logging
                    let team_member_name = sqlx::query_scalar::<_, String>(
                        "SELECT COALESCE(first_name || ' ' || last_name, first_name, email, 'Unknown') 
                         FROM users WHERE id = $1"
                    )
                    .bind(assignment.assigned_to)
                    .fetch_optional(db.get_ref())
                    .await
                    .unwrap_or_else(|_| None)
                    .unwrap_or_else(|| "Unknown".to_string());

                    info!(
                        "[Auto-Assignment] [Reply] ✅ Successfully auto-assigned conversation {} to team member: {} (ID: {}, assignment_id: {})",
                        message.conversation_id.unwrap_or_default(),
                        team_member_name,
                        assignment.assigned_to,
                        assignment.id
                    );
                    // Notify the assigned team member via WebSocket
                    broadcast_chat_assigned(
                        user_map.get_ref(),
                        db.get_ref(),
                        message.conversation_id.unwrap_or_default(),
                        assignment.assigned_to,
                        None,
                        "auto",
                        sid,
                    )
                    .await;
                }
                Ok(None) => {
                    info!(
                        "[Auto-Assignment] [Reply] ⚠️ No available team members found for auto-assignment of conversation {} (store: {})",
                        message.conversation_id.unwrap_or_default(), sid
                    );
                }
                Err(e) => {
                    warn!(
                        "[Auto-Assignment] [Reply] ❌ Failed to auto-assign conversation {} to store {}: {}",
                        message.conversation_id.unwrap_or_default(), sid, e
                    );
                }
            }
        }
    } else {
        info!(
            "[Auto-Assignment] [Reply] Message {} is not a store conversation (no store_id), skipping auto-assignment",
            message.id
        );
    }

    // Get conversation for LiveKit room info
    let conversation = chat_service
        .get_conversation_with_room_for_user(user_id, message.conversation_id.unwrap_or_default())
        .await?;

    // Use smart delivery (LiveKit → WebSocket → Firebase)
    smart_deliver_message(
        &message,
        &conversation,
        recipient_id,
        user_map.get_ref(),
        db.get_ref(),
        redis.get_ref(),
        config.get_ref(),
        store_id,
    )
    .await;

    Ok(HttpResponse::Ok().json(ApiResponse::success(message, "Reply sent successfully")))
}

/// POST /v1/chat/messages/forward - forward a message to one or more recipients
pub async fn forward_message(
    req: HttpRequest,
    db: web::Data<DbPool>,
    redis: web::Data<RedisClient>,
    config: web::Data<Config>,
    user_map: web::Data<UserConnMap>,
    body: web::Json<ForwardMessageRequest>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let chat_service = ChatService::new(db.get_ref().clone());
    let request = body.into_inner();

    // Build list of (recipient_id, store_id) pairs
    let mut recipients: Vec<(Uuid, Option<Uuid>)> = Vec::new();

    // Add direct recipient_ids (user-to-user conversations)
    if let Some(recipient_ids) = request.recipient_ids {
        for recipient_id in recipient_ids {
            recipients.push((recipient_id, None));
        }
    }

    // Resolve store_ids to owner_ids and add them
    if let Some(store_ids) = request.store_ids {
        for store_id in store_ids {
            info!(
                "Resolving store_id {} to owner_id for forward message",
                store_id
            );
            match get_store_owner_id_from_uuid(db.get_ref(), store_id).await {
                Ok(owner_id) => {
                    info!("Resolved store_id {} to owner_id {}", store_id, owner_id);
                    recipients.push((owner_id, Some(store_id)));
                }
                Err(e) => {
                    error!("Failed to resolve store_id {}: {}", store_id, e);
                    return Err(e);
                }
            }
        }
    }

    if recipients.is_empty() {
        return Err(AppError::BadRequestError(
            "At least one recipient_id or store_id must be provided".to_string(),
        ));
    }

    let forwarded_messages = chat_service
        .forward_message(user_id, request.message_id, recipients)
        .await?;

    // Deliver each forwarded message using smart delivery (LiveKit → WebSocket → Firebase)
    for message in &forwarded_messages {
        // Determine the recipient (the other participant in the conversation)
        let conversation = sqlx::query_as::<_, crate::models::chat::Conversation>(
            r#"
            SELECT *
            FROM conversations
            WHERE id = $1
            LIMIT 1
            "#,
        )
        .bind(message.conversation_id.unwrap_or_default())
        .fetch_one(db.get_ref())
        .await?;

        let recipient_id = if conversation.participant1_id == user_id {
            conversation.participant2_id
        } else {
            conversation.participant1_id
        };

        // Use smart delivery for this forwarded message
        smart_deliver_message(
            message,
            &conversation,
            recipient_id,
            user_map.get_ref(),
            db.get_ref(),
            redis.get_ref(),
            config.get_ref(),
            conversation.store_id,
        )
        .await;
    }

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        forwarded_messages,
        "Message(s) forwarded successfully",
    )))
}

/// POST /v1/chat/conversations/{conversation_id}/typing - send typing indicator
pub async fn send_typing_indicator(
    req: HttpRequest,
    db: web::Data<DbPool>,
    redis: web::Data<RedisClient>,
    user_map: web::Data<UserConnMap>,
    group_service: web::Data<GroupChatService>,
    path: web::Path<Uuid>,
    body: web::Json<crate::models::chat::TypingIndicatorRequest>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let conversation_id = path.into_inner();
    let is_typing = body.into_inner().is_typing;

    let chat_service = ChatService::new(db.get_ref().clone());

    // Group conversations broadcast the typing indicator to every other active member,
    // rather than computing a single recipient from participant1/2_id.
    if group_service.is_group_conversation(conversation_id).await? {
        group_service.verify_participant(conversation_id, user_id).await?;

        let user_name: Option<String> = sqlx::query_scalar(
            "SELECT COALESCE(first_name, last_name) FROM users WHERE id = $1",
        )
        .bind(user_id)
        .fetch_optional(db.get_ref())
        .await?
        .flatten();

        let participant_ids = group_service.get_active_participants(conversation_id).await?;
        for recipient_id in participant_ids {
            if recipient_id == user_id {
                continue;
            }
            let ws_message = WsOutgoingMessage::TypingIndicator {
                conversation_id: conversation_id.to_string(),
                user_id: user_id.to_string(),
                user_name: user_name.clone(),
                is_typing,
            };
            send_chat_message_notification(
                user_map.get_ref(),
                &recipient_id.to_string(),
                ws_message,
            );
        }

        return Ok(HttpResponse::Ok().json(ApiResponse::<()>::message_only("Typing indicator sent")));
    }

    // Verify user is participant in conversation
    let conversation = chat_service
        .assert_conversation_participant(conversation_id, user_id)
        .await?;

    // Determine recipient
    let recipient_id = if conversation.participant1_id == user_id {
        conversation.participant2_id
    } else {
        conversation.participant1_id
    };

    // Fetch user name
    let user_name: Option<String> = sqlx::query_scalar(
        r#"
        SELECT COALESCE(first_name, last_name)
        FROM users
        WHERE id = $1
        "#,
    )
    .bind(user_id)
    .fetch_optional(db.get_ref())
    .await?
    .flatten();

    let recipient_id_str = recipient_id.to_string();

    // Try LiveKit first if room exists
    if let Some(room_name) = &conversation.room_name {
        match LiveKitTokenService::is_participant_in_room(room_name, &recipient_id_str).await {
            Ok(true) => {
                // Send via LiveKit
                let livekit_payload = serde_json::json!({
                    "type": "typing_indicator",
                    "data": {
                        "conversation_id": conversation_id.to_string(),
                        "user_id": user_id.to_string(),
                        "user_name": user_name,
                        "is_typing": is_typing,
                    }
                });

                let payload_bytes = serde_json::to_vec(&livekit_payload).unwrap_or_default();

                if let Ok(_) = LiveKitTokenService::send_data_to_room(
                    room_name,
                    payload_bytes,
                    Some(vec![recipient_id_str.clone()]),
                    Some("typing_indicator".to_string()),
                )
                .await
                {
                    info!(
                        "Typing indicator sent via LiveKit: user={}, conversation={}, is_typing={}",
                        user_id, conversation_id, is_typing
                    );
                }
            }
            _ => {}
        }
    }

    // Always send via WebSocket as well (fallback)
    let ws_message = WsOutgoingMessage::TypingIndicator {
        conversation_id: conversation_id.to_string(),
        user_id: user_id.to_string(),
        user_name,
        is_typing,
    };

    send_chat_message_notification(user_map.get_ref(), &recipient_id_str, ws_message);

    Ok(HttpResponse::Ok().json(ApiResponse::<()>::message_only("Typing indicator sent")))
}

/// POST /v1/chat/messages/{message_id}/reactions - add reaction to message
pub async fn add_reaction(
    req: HttpRequest,
    db: web::Data<DbPool>,
    redis: web::Data<RedisClient>,
    user_map: web::Data<UserConnMap>,
    path: web::Path<Uuid>,
    body: web::Json<crate::models::chat::AddReactionRequest>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let message_id = path.into_inner();
    let reaction = body.into_inner().reaction;

    let chat_service = ChatService::new(db.get_ref().clone());

    // Add reaction
    let reaction_dto = chat_service
        .add_reaction(user_id, message_id, reaction.clone())
        .await?;

    // Get message and conversation for real-time delivery
    let message = sqlx::query_as::<_, crate::models::chat::Message>(
        r#"
        SELECT *
        FROM messages
        WHERE id = $1
        LIMIT 1
        "#,
    )
    .bind(message_id)
    .fetch_one(db.get_ref())
    .await?;

    let conversation = sqlx::query_as::<_, crate::models::chat::Conversation>(
        r#"
        SELECT *
        FROM conversations
        WHERE id = $1
        LIMIT 1
        "#,
    )
    .bind(message.conversation_id.unwrap_or_default())
    .fetch_one(db.get_ref())
    .await?;

    // Determine recipient (other participant)
    let recipient_id = if conversation.participant1_id == user_id {
        conversation.participant2_id
    } else {
        conversation.participant1_id
    };

    let recipient_id_str = recipient_id.to_string();

    // Try LiveKit first if room exists
    if let Some(room_name) = &conversation.room_name {
        match LiveKitTokenService::is_participant_in_room(room_name, &recipient_id_str).await {
            Ok(true) => {
                let livekit_payload = serde_json::json!({
                    "type": "reaction_added",
                    "data": {
                        "message_id": message_id.to_string(),
                        "conversation_id": conversation.id.to_string(),
                        "reaction": reaction,
                        "user_id": user_id.to_string(),
                        "user_name": reaction_dto.user_name.clone(),
                    }
                });

                let payload_bytes = serde_json::to_vec(&livekit_payload).unwrap_or_default();

                if let Ok(_) = LiveKitTokenService::send_data_to_room(
                    room_name,
                    payload_bytes,
                    Some(vec![recipient_id_str.clone()]),
                    Some("reaction_added".to_string()),
                )
                .await
                {
                    info!(
                        "Reaction added notification sent via LiveKit: message={}, reaction={}",
                        message_id, reaction
                    );
                }
            }
            _ => {}
        }
    }

    // Send via WebSocket
    let ws_message = WsOutgoingMessage::ReactionAdded {
        message_id: message_id.to_string(),
        conversation_id: conversation.id.to_string(),
        reaction: reaction.clone(),
        user_id: user_id.to_string(),
        user_name: reaction_dto.user_name.clone(),
    };

    send_chat_message_notification(user_map.get_ref(), &recipient_id_str, ws_message);

    Ok(HttpResponse::Ok().json(ApiResponse::success(reaction_dto, "Reaction added")))
}

/// DELETE /v1/chat/messages/{message_id}/reactions - remove reaction from message
pub async fn remove_reaction(
    req: HttpRequest,
    db: web::Data<DbPool>,
    redis: web::Data<RedisClient>,
    user_map: web::Data<UserConnMap>,
    path: web::Path<Uuid>,
    body: web::Json<crate::models::chat::RemoveReactionRequest>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let message_id = path.into_inner();
    let reaction = body.into_inner().reaction;

    let chat_service = ChatService::new(db.get_ref().clone());

    // Get message and conversation before removing (for notifications)
    let message = sqlx::query_as::<_, crate::models::chat::Message>(
        r#"
        SELECT *
        FROM messages
        WHERE id = $1
        LIMIT 1
        "#,
    )
    .bind(message_id)
    .fetch_one(db.get_ref())
    .await?;

    let conversation = sqlx::query_as::<_, crate::models::chat::Conversation>(
        r#"
        SELECT *
        FROM conversations
        WHERE id = $1
        LIMIT 1
        "#,
    )
    .bind(message.conversation_id.unwrap_or_default())
    .fetch_one(db.get_ref())
    .await?;

    // Remove reaction
    chat_service
        .remove_reaction(user_id, message_id, reaction.clone())
        .await?;

    // Determine recipient
    let recipient_id = if conversation.participant1_id == user_id {
        conversation.participant2_id
    } else {
        conversation.participant1_id
    };

    let recipient_id_str = recipient_id.to_string();

    // Try LiveKit first
    if let Some(room_name) = &conversation.room_name {
        match LiveKitTokenService::is_participant_in_room(room_name, &recipient_id_str).await {
            Ok(true) => {
                let livekit_payload = serde_json::json!({
                    "type": "reaction_removed",
                    "data": {
                        "message_id": message_id.to_string(),
                        "conversation_id": conversation.id.to_string(),
                        "reaction": reaction,
                        "user_id": user_id.to_string(),
                    }
                });

                let payload_bytes = serde_json::to_vec(&livekit_payload).unwrap_or_default();

                if let Ok(_) = LiveKitTokenService::send_data_to_room(
                    room_name,
                    payload_bytes,
                    Some(vec![recipient_id_str.clone()]),
                    Some("reaction_removed".to_string()),
                )
                .await
                {
                    info!(
                        "Reaction removed notification sent via LiveKit: message={}, reaction={}",
                        message_id, reaction
                    );
                }
            }
            _ => {}
        }
    }

    // Send via WebSocket
    let ws_message = WsOutgoingMessage::ReactionRemoved {
        message_id: message_id.to_string(),
        conversation_id: conversation.id.to_string(),
        reaction: reaction.clone(),
        user_id: user_id.to_string(),
    };

    send_chat_message_notification(user_map.get_ref(), &recipient_id_str, ws_message);

    Ok(HttpResponse::Ok().json(ApiResponse::<()>::message_only("Reaction removed")))
}

/// GET /v1/chat/messages/{message_id}/reactions - get all reactions for a message
pub async fn get_message_reactions(
    req: HttpRequest,
    db: web::Data<DbPool>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let message_id = path.into_inner();

    let chat_service = ChatService::new(db.get_ref().clone());

    let reactions = chat_service
        .get_reactions_for_message(message_id, user_id)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(reactions, "Reactions retrieved")))
}

/// Helper function to deliver message edit event via LiveKit and WebSocket
async fn smart_deliver_message_edit(
    message: &crate::models::chat::MessageDto,
    conversation: &crate::models::chat::Conversation,
    recipient_id: Uuid,
    user_map: &UserConnMap,
) {
    let recipient_id_str = recipient_id.to_string();

    // 1. Try LiveKit data channel if room exists
    if let Some(room_name) = &conversation.room_name {
        match LiveKitTokenService::is_participant_in_room(room_name, &recipient_id_str).await {
            Ok(true) => {
                info!(
                    "Recipient {} is in LiveKit room {}, sending edit via data channel",
                    recipient_id, room_name
                );

                let livekit_payload = serde_json::json!({
                    "type": "message_edited",
                    "message_id": message.id.to_string(),
                    "conversation_id": message.conversation_id.or(message.group_conversation_id).unwrap_or_default().to_string(),
                    "message_text": message.message_text,
                    "edited_at": message.edited_at.map(|dt| dt.to_rfc3339()),
                });

                let payload_bytes = serde_json::to_vec(&livekit_payload).unwrap_or_default();

                if let Err(e) = LiveKitTokenService::send_data_to_room(
                    room_name,
                    payload_bytes,
                    Some(vec![recipient_id_str.clone()]),
                    Some("message_edited".to_string()),
                )
                .await
                {
                    warn!(
                        "LiveKit edit delivery failed for message {}: {}",
                        message.id, e
                    );
                } else {
                    info!(
                        "Message edit {} delivered via LiveKit to recipient {}",
                        message.id, recipient_id
                    );
                }
            }
            _ => {
                // Recipient not in room, will use WebSocket
            }
        }
    }

    // 2. Always send WebSocket notification
    let reply_to_json = message
        .reply_to
        .as_ref()
        .map(|r| serde_json::to_value(r).unwrap_or(serde_json::Value::Null));
    let (custom_event_type, custom_payload) = message
        .custom_payload
        .as_ref()
        .map(|c| (Some(c.event_type.clone()), Some(c.payload.clone())))
        .unwrap_or((None, None));
    let ws_message = WsOutgoingMessage::MessageEdited {
        message_id: message.id.to_string(),
        conversation_id: message.conversation_id.or(message.group_conversation_id).unwrap_or_default().to_string(),
        message_text: message.message_text.clone(),
        edited_at: message.edited_at.map(|dt| dt.to_rfc3339()),
        custom_event_type,
        custom_payload,
    };

    send_chat_message_notification(user_map, &recipient_id_str, ws_message);
}

/// Helper function to deliver message delete event via LiveKit and WebSocket
async fn smart_deliver_message_delete(
    message_id: Uuid,
    conversation_id: Uuid,
    recipient_id: Uuid,
    user_map: &UserConnMap,
    db: &DbPool,
) {
    let recipient_id_str = recipient_id.to_string();

    // Get conversation for room name
    if let Ok(conversation) = sqlx::query_as::<_, crate::models::chat::Conversation>(
        "SELECT * FROM conversations WHERE id = $1",
    )
    .bind(conversation_id)
    .fetch_optional(db)
    .await
    {
        if let Some(conv) = conversation {
            // 1. Try LiveKit data channel if room exists
            if let Some(room_name) = &conv.room_name {
                match LiveKitTokenService::is_participant_in_room(room_name, &recipient_id_str)
                    .await
                {
                    Ok(true) => {
                        info!(
                            "Recipient {} is in LiveKit room {}, sending delete via data channel",
                            recipient_id, room_name
                        );

                        let livekit_payload = serde_json::json!({
                            "type": "message_deleted",
                            "message_id": message_id.to_string(),
                            "conversation_id": conversation_id.to_string(),
                        });

                        let payload_bytes =
                            serde_json::to_vec(&livekit_payload).unwrap_or_default();

                        if let Err(e) = LiveKitTokenService::send_data_to_room(
                            room_name,
                            payload_bytes,
                            Some(vec![recipient_id_str.clone()]),
                            Some("message_deleted".to_string()),
                        )
                        .await
                        {
                            warn!(
                                "LiveKit delete delivery failed for message {}: {}",
                                message_id, e
                            );
                        } else {
                            info!(
                                "Message delete {} delivered via LiveKit to recipient {}",
                                message_id, recipient_id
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

    // 2. Always send WebSocket notification
    let ws_message = WsOutgoingMessage::MessageDeleted {
        message_id: message_id.to_string(),
        conversation_id: conversation_id.to_string(),
    };

    send_chat_message_notification(user_map, &recipient_id_str, ws_message);
}

/// PATCH /v1/chat/messages/{message_id} - edit a text message
pub async fn edit_message(
    req: HttpRequest,
    db: web::Data<DbPool>,
    user_map: web::Data<UserConnMap>,
    path: web::Path<Uuid>,
    body: web::Json<EditMessageRequest>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let message_id = path.into_inner();
    let edit_request = body.into_inner();

    let chat_service = ChatService::new(db.get_ref().clone());

    // Determine payload and edit type: custom, cart, or plain text
    let (new_payload, is_cart, is_custom) = if let Some(event_type) = &edit_request.custom_event_type {
        // Custom message edit: same JSON shape as send (event_type + payload)
        let payload = edit_request
            .custom_payload
            .clone()
            .unwrap_or(serde_json::Value::Null);
        let custom_json = serde_json::json!({
            "event_type": event_type,
            "payload": payload
        });
        let json_str = serde_json::to_string(&custom_json)
            .map_err(|e| AppError::ValidationError(format!("Invalid custom payload: {}", e)))?;
        (json_str, false, true)
    } else if let Some(cart_payload) = edit_request.cart {
        // Cart edit
        if let Some(items) = cart_payload.get("items") {
            if !items.is_array() || items.as_array().map(|a| a.is_empty()).unwrap_or(true) {
                return Err(AppError::ValidationError(
                    "cart.items must be a non-empty array".to_string(),
                ));
            }
        }
        let cart_json = serde_json::to_string(&cart_payload)
            .map_err(|e| AppError::ValidationError(format!("Invalid cart payload JSON: {}", e)))?;
        (cart_json, true, false)
    } else {
        // Plain text edit
        (edit_request.message_text, false, false)
    };

    // Edit the message
    let updated_message = chat_service
        .edit_message(user_id, message_id, &new_payload, is_cart, is_custom)
        .await?;

    // Get conversation to find recipient
    let conversation = chat_service
        .get_conversation_with_room_for_user(user_id, updated_message.conversation_id.unwrap_or_default())
        .await?;

    // Determine recipient (the other participant)
    let recipient_id = if conversation.participant1_id == user_id {
        conversation.participant2_id
    } else {
        conversation.participant1_id
    };

    // Deliver edit notification via LiveKit and WebSocket
    smart_deliver_message_edit(
        &updated_message,
        &conversation,
        recipient_id,
        user_map.get_ref(),
    )
    .await;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        updated_message,
        "Message edited successfully",
    )))
}

/// DELETE /v1/chat/messages/{message_id} - delete a message
pub async fn delete_message(
    req: HttpRequest,
    db: web::Data<DbPool>,
    user_map: web::Data<UserConnMap>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let message_id = path.into_inner();

    let chat_service = ChatService::new(db.get_ref().clone());

    // Get message before deletion to find conversation and recipient
    let message = sqlx::query_as::<_, crate::models::chat::Message>(
        r#"
        SELECT m.*
        FROM messages m
        INNER JOIN conversations c ON c.id = m.conversation_id
        WHERE m.id = $1
          AND (c.participant1_id = $2 OR c.participant2_id = $2 OR c.team_participant_id = $2)
          AND m.sender_id = $2
        "#,
    )
    .bind(message_id)
    .bind(user_id)
    .fetch_optional(db.get_ref())
    .await?
    .ok_or_else(|| {
        AppError::BadRequestError("Message not found or you don't have permission".to_string())
    })?;

    let conversation_id = message.conversation_id.unwrap_or_default();

    // Determine recipient (the other participant)
    let conversation = chat_service
        .get_conversation_with_room_for_user(user_id, conversation_id)
        .await?;

    let recipient_id = if conversation.participant1_id == user_id {
        conversation.participant2_id
    } else {
        conversation.participant1_id
    };

    // Delete the message
    chat_service.delete_message(user_id, message_id).await?;

    // Deliver delete notification via LiveKit and WebSocket
    smart_deliver_message_delete(
        message_id,
        conversation_id,
        recipient_id,
        user_map.get_ref(),
        db.get_ref(),
    )
    .await;

    Ok(HttpResponse::Ok().json(ApiResponse::<()>::message_only(
        "Message deleted successfully",
    )))
}

// ============== KEYWORD/CATEGORY CHAT REQUEST HANDLERS ==============

/// List pending keyword/category chat requests for the authenticated user
pub async fn list_my_chat_requests(
    req: HttpRequest,
    db: web::Data<DbPool>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let keyword_chat_service = KeywordChatService::new(db.get_ref().clone());

    let requests = keyword_chat_service.list_user_requests(user_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(requests, "Chat requests retrieved")))
}

/// List all incoming keyword/category chat requests across ALL stores the user owns/manages
/// This is the preferred endpoint for vendors to see all their incoming requests
pub async fn list_incoming_chat_requests(
    req: HttpRequest,
    db: web::Data<DbPool>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let keyword_chat_service = KeywordChatService::new(db.get_ref().clone());

    let requests = keyword_chat_service
        .list_store_requests_for_user(user_id)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        requests,
        "Incoming chat requests retrieved",
    )))
}

/// List pending keyword/category chat requests for a store (vendor view)
pub async fn list_store_chat_requests(
    req: HttpRequest,
    db: web::Data<DbPool>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    let _user_id = extract_user_id(&req)?;
    let store_id = path.into_inner();

    // TODO: Verify user has permission to view this store's requests

    let keyword_chat_service = KeywordChatService::new(db.get_ref().clone());
    let requests = keyword_chat_service.list_store_requests(store_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        requests,
        "Store chat requests retrieved",
    )))
}

/// Vendor accepts a keyword/category chat request
pub async fn accept_chat_request(
    req: HttpRequest,
    db: web::Data<DbPool>,
    redis: web::Data<RedisClient>,
    config: web::Data<Config>,
    user_map: web::Data<UserConnMap>,
    path: web::Path<Uuid>,
    body: web::Json<crate::models::chat::AcceptKeywordChatRequest>,
) -> Result<HttpResponse, AppError> {
    let vendor_user_id = extract_user_id(&req)?;
    let request_id = path.into_inner();
    let payload = body.into_inner();

    let keyword_chat_service = KeywordChatService::new(db.get_ref().clone());
    let chat_service = ChatService::new(db.get_ref().clone());

    // Accept the request and create conversation + first message
    let (request_dto, message) = keyword_chat_service
        .accept_request_and_send_message(
            request_id,
            payload.store_id,
            vendor_user_id,
            payload.message_text,
            &chat_service,
        )
        .await?;

    // Get the customer ID to send them a notification
    let customer_id = request_dto.user_id;

    // Send WebSocket notification to the customer that their request was accepted
    let ws_notification = WsOutgoingMessage::ChatRequestAccepted {
        request_id: request_dto.id.to_string(),
        conversation_id: request_dto.conversation_id.map(|c| c.to_string()),
        store_id: payload.store_id.to_string(),
        keyword_id: request_dto.keyword_id.map(|k| k.to_string()),
        keyword_name: request_dto.keyword_name.clone(),
        store_category_id: request_dto.store_category_id,
    };

    // Send to customer via WebSocket
    send_chat_message_notification(
        user_map.get_ref(),
        &customer_id.to_string(),
        ws_notification,
    );
    info!(
        "Sent ChatRequestAccepted notification to customer {}",
        customer_id
    );

    // Also deliver the first message via smart delivery
    if let Some(conversation_id) = request_dto.conversation_id {
        let conversation = chat_service
            .get_conversation_with_room_for_user(vendor_user_id, conversation_id)
            .await?;

        smart_deliver_message(
            &message,
            &conversation,
            customer_id,
            user_map.get_ref(),
            db.get_ref(),
            redis.get_ref(),
            config.get_ref(),
            Some(payload.store_id),
        )
        .await;
    }

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        serde_json::json!({
            "request": request_dto,
            "message": message,
        }),
        "Chat request accepted and conversation created",
    )))
}

/// Vendor declines a keyword/category chat request
pub async fn decline_chat_request(
    req: HttpRequest,
    db: web::Data<DbPool>,
    path: web::Path<Uuid>,
    body: web::Json<crate::models::chat::DeclineChatRequestPayload>,
) -> Result<HttpResponse, AppError> {
    let _vendor_user_id = extract_user_id(&req)?;
    let request_id = path.into_inner();
    let payload = body.into_inner();

    let keyword_chat_service = KeywordChatService::new(db.get_ref().clone());
    keyword_chat_service
        .decline_request(request_id, payload.store_id)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::<()>::message_only("Chat request declined")))
}

/// Get all messages for a keyword/category chat request
pub async fn get_request_messages(
    req: HttpRequest,
    db: web::Data<DbPool>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let request_id = path.into_inner();

    // Verify user owns this request or is a target vendor
    let request: Option<crate::models::chat::KeywordCategoryChatRequest> = sqlx::query_as(
        r#"
        SELECT r.* FROM keyword_category_chat_requests r
        WHERE r.id = $1
          AND (
              r.user_id = $2
              OR EXISTS (
                  SELECT 1 FROM keyword_category_chat_request_targets t
                  JOIN stores s ON s.id = t.store_id
                  WHERE t.request_id = r.id AND s.owner_id = $2
              )
          )
        "#,
    )
    .bind(request_id)
    .bind(user_id)
    .fetch_optional(db.get_ref())
    .await?;

    if request.is_none() {
        return Err(AppError::NotFoundError(
            "Request not found or access denied".to_string(),
        ));
    }

    let keyword_chat_service = KeywordChatService::new(db.get_ref().clone());
    let messages = keyword_chat_service
        .get_request_messages(request_id)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(messages, "Request messages")))
}

/// Add a message to an existing keyword/category chat request
pub async fn add_message_to_request(
    req: HttpRequest,
    db: web::Data<DbPool>,
    path: web::Path<Uuid>,
    body: web::Json<crate::models::chat::AddMessageToRequestPayload>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let request_id = path.into_inner();
    let payload = body.into_inner();

    // Verify user owns this request and it's still pending
    let request: Option<crate::models::chat::KeywordCategoryChatRequest> = sqlx::query_as(
        r#"
        SELECT * FROM keyword_category_chat_requests
        WHERE id = $1
          AND user_id = $2
          AND status = 'pending'
          AND expires_at > NOW()
        "#,
    )
    .bind(request_id)
    .bind(user_id)
    .fetch_optional(db.get_ref())
    .await?;

    let request = request.ok_or_else(|| {
        AppError::BadRequestError("Request not found, not yours, or no longer pending".to_string())
    })?;

    let keyword_chat_service = KeywordChatService::new(db.get_ref().clone());
    let message = keyword_chat_service
        .add_message_to_request(request.id, &payload.message_text)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(message, "Message added to request")))
}

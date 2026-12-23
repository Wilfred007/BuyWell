use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use log::{error, info};
use uuid::Uuid;

use crate::{
    db::DbPool,
    errors::AppError,
    handlers::ws_handler::{send_chat_message_notification, UserConnMap, WsOutgoingMessage},
    middleware::AuthenticatedUser,
    models::{
        chat::conversation::SendMessageRequest,
        group_chat::CreateGroupRequest,
        response::ApiResponse,
    },
    services::{chat_service::ChatService, GroupChatService},
};

/// Extract authenticated user ID from request
fn get_user_id(req: &HttpRequest) -> Result<Uuid, AppError> {
    req.extensions()
        .get::<AuthenticatedUser>()
        .map(|u| u.user_id)
        .ok_or_else(|| AppError::AuthenticationError("Unauthorized".into()))
}

/// POST /v1/chat/groups
/// Create a new group conversation
pub async fn create_group(
    req: HttpRequest,
    group_service: web::Data<GroupChatService>,
    body: web::Json<CreateGroupRequest>,
) -> Result<HttpResponse, AppError> {
    let creator_id = get_user_id(&req)?;
    
    info!("User {} creating group: {}", creator_id, body.name);
    
    let group_dto = group_service
        .create_group(creator_id, body.into_inner())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        group_dto,
        "Group created successfully",
    )))
}

/// GET /v1/chat/conversations/{id}
/// Get conversation details (supports both 1:1 and group)
pub async fn get_conversation(
    req: HttpRequest,
    db: web::Data<DbPool>,
    group_service: web::Data<GroupChatService>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    let user_id = get_user_id(&req)?;
    let conversation_id = path.into_inner();

    // Check conversation type
    let conv_type: Option<String> = sqlx::query_scalar(
        "SELECT conversation_type FROM conversations WHERE id = $1",
    )
    .bind(conversation_id)
    .fetch_optional(db.get_ref())
    .await
    .map_err(|e| {
        error!("Failed to get conversation type: {}", e);
        AppError::DatabaseError(e.to_string())
    })?;

    match conv_type.as_deref() {
        Some("group") => {
            let group_dto = group_service
                .get_group_conversation(conversation_id, user_id)
                .await?;
            Ok(HttpResponse::Ok().json(ApiResponse::success(group_dto, "Group conversation")))
        }
        Some("user_to_user") | Some("user_to_vendor") => {
            // Fall back to existing 1:1 conversation handler
            // For now, return a simple response
            // TODO: Integrate with existing chat handler logic
            Ok(HttpResponse::Ok().json(ApiResponse::success(
                serde_json::json!({
                    "id": conversation_id.to_string(),
                    "type": conv_type.unwrap(),
                    "message": "1:1 conversation (existing handler)"
                }),
                "Conversation details",
            )))
        }
        _ => Err(AppError::NotFoundError("Conversation not found".into())),
    }
}

/// POST /v1/chat/messages
/// Send a message (supports both 1:1 and group)
pub async fn send_message(
    req: HttpRequest,
    db: web::Data<DbPool>,
    user_map: web::Data<UserConnMap>,
    chat_service: web::Data<ChatService>,
    group_service: web::Data<GroupChatService>,
    body: web::Json<SendMessageRequest>,
) -> Result<HttpResponse, AppError> {
    let sender_id = get_user_id(&req)?;
    let request = body.into_inner();

    // Check if this is a group message
    if let Some(conv_id) = request.conversation_id {
        let is_group = group_service.is_group_conversation(conv_id).await?;

        if is_group {
            info!("Sending group message to conversation {}", conv_id);

            // Verify sender is a participant
            group_service.verify_participant(conv_id, sender_id).await?;

            // Send message using chat service
            let message_dto = chat_service
                .send_text_message(sender_id, &request)
                .await?;

            // Broadcast to all participants except sender
            let participant_ids = group_service.get_active_participants(conv_id).await?;

            for recipient_id in participant_ids {
                if recipient_id == sender_id {
                    continue;
                }

                let reply_to_json = message_dto
                    .reply_to
                    .as_ref()
                    .map(|r| serde_json::to_value(r).ok())
                    .flatten();

                send_chat_message_notification(
                    user_map.get_ref(),
                    &recipient_id.to_string(),
                    WsOutgoingMessage::ChatMessageReceived {
                        message_id: message_dto.id.to_string(),
                        conversation_id: conv_id.to_string(),
                        sender_id: sender_id.to_string(),
                        sender_name: message_dto.sender_name.clone(),
                        sender_full_name: message_dto.sender_full_name.clone(),
                        sender_profile_image_url: message_dto.sender_profile_image_url.clone(),
                        message_text: message_dto.message_text.clone(),
                        message_type: message_dto.message_type.clone(),
                        file_name: message_dto.file_name.clone(),
                        file_url: message_dto.file_url.clone(),
                        thumbnail_url: message_dto.thumbnail_url.clone(),
                        mime_type: message_dto.mime_type.clone(),
                        file_size: message_dto.file_size,
                        file_duration: message_dto.file_duration,
                        reply_to: reply_to_json,
                        is_forwarded: Some(message_dto.is_forwarded),
                        created_at: message_dto.created_at.to_rfc3339(),
                        amount: None,
                        payment_request_id: None,
                        money_status: None,
                        custom_event_type: None,
                        custom_payload: None,
                    },
                );
            }

            return Ok(HttpResponse::Ok().json(ApiResponse::success(
                message_dto,
                "Group message sent",
            )));
        }
    }

    // Fall back to existing 1:1 message logic
    let message_dto = chat_service
        .send_text_message(sender_id, &request)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(message_dto, "Message sent")))
}

/// POST /v1/chat/conversations/{id}/read
/// Mark messages as read (supports both 1:1 and group)
pub async fn mark_read(
    req: HttpRequest,
    db: web::Data<DbPool>,
    group_service: web::Data<GroupChatService>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    let user_id = get_user_id(&req)?;
    let conversation_id = path.into_inner();

    // Check if it's a group conversation
    let is_group = group_service.is_group_conversation(conversation_id).await?;

    if is_group {
        info!("Marking group messages as read for user {} in conversation {}", user_id, conversation_id);

        // Get unread message IDs
        let message_ids = group_service
            .get_unread_message_ids(conversation_id, user_id)
            .await?;

        if !message_ids.is_empty() {
            group_service
                .mark_messages_read(conversation_id, user_id, message_ids.clone())
                .await?;
            
            info!("Marked {} messages as read", message_ids.len());
        }

        return Ok(HttpResponse::Ok().json(ApiResponse::success(
            serde_json::json!({ "marked_count": message_ids.len() }),
            "Messages marked as read",
        )));
    }

    // Fall back to existing 1:1 read logic
    // Update read_at timestamp for 1:1 messages
    sqlx::query(
        r#"
        UPDATE messages
        SET read_at = NOW()
        WHERE conversation_id = $1
        AND sender_id != $2
        AND read_at IS NULL
        "#,
    )
    .bind(conversation_id)
    .bind(user_id)
    .execute(db.get_ref())
    .await
    .map_err(|e| {
        error!("Failed to mark 1:1 messages as read: {}", e);
        AppError::DatabaseError(e.to_string())
    })?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        (),
        "Messages marked as read",
    )))
}

/// GET /v1/chat/groups
/// List all groups the user is a member of
pub async fn list_user_groups(
    req: HttpRequest,
    db: web::Data<DbPool>,
    group_service: web::Data<GroupChatService>,
) -> Result<HttpResponse, AppError> {
    let user_id = get_user_id(&req)?;

    // Get all group conversation IDs where user is a participant
    // NOTE: no DISTINCT here. conversation_participants has UNIQUE(conversation_id, user_id),
    // so filtering by one user_id already yields at most one row per conversation. DISTINCT
    // would force every ORDER BY column into the select list (Postgres 42P10), which broke
    // this endpoint with a 500.
    let conversation_ids: Vec<Uuid> = sqlx::query_scalar(
        r#"
        SELECT cp.conversation_id
        FROM conversation_participants cp
        JOIN conversations c ON c.id = cp.conversation_id
        WHERE cp.user_id = $1
        AND cp.left_at IS NULL
        AND c.conversation_type = 'group'
        ORDER BY c.last_message_at DESC NULLS LAST
        "#,
    )
    .bind(user_id)
    .fetch_all(db.get_ref())
    .await
    .map_err(|e| {
        error!("Failed to get user's groups: {}", e);
        AppError::DatabaseError(e.to_string())
    })?;

    // Fetch full DTOs for each group
    let mut groups = Vec::new();
    for conv_id in conversation_ids {
        if let Ok(group_dto) = group_service.get_group_conversation(conv_id, user_id).await {
            groups.push(group_dto);
        }
    }

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        groups,
        "User groups retrieved",
    )))
}

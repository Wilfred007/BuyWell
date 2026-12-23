use crate::{
    db::DbPool,
    errors::AppError,
    handlers::ws_handler::{send_chat_message_notification, UserConnMap, WsOutgoingMessage},
    middleware::AuthenticatedUser,
    models::{
        chat::{AddMemberRequest, CreateGroupRequest, SendMessageRequest},
        response::ApiResponse,
    },
    services::{chat_service::ChatService, ContactGroupService},
};
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use std::sync::Arc;
use uuid::Uuid;

/// Extract user ID from authenticated request
fn extract_user_id(req: &HttpRequest) -> Result<Uuid, AppError> {
    let binding = req.extensions();
    let authenticated_user = binding
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Unauthorized".to_string()))?;
    Ok(authenticated_user.user_id)
}

/// POST /v1/contact-groups
pub async fn create_group(
    req: HttpRequest,
    group_service: web::Data<Arc<ContactGroupService>>,
    body: web::Json<CreateGroupRequest>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let (group, conversation) = group_service.create_group(user_id, body.into_inner()).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        serde_json::json!({
            "group": group,
            "conversation": conversation
        }),
        "Group created successfully",
    )))
}

/// POST /v1/contact-groups/{id}/members
pub async fn add_members(
    req: HttpRequest,
    group_service: web::Data<Arc<ContactGroupService>>,
    path: web::Path<Uuid>,
    body: web::Json<AddMemberRequest>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let group_id = path.into_inner();
    group_service
        .add_members(group_id, user_id, body.into_inner())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        (),
        "Members added/invited successfully",
    )))
}

/// POST /v1/contact-groups/{group_conversation_id}/messages
/// Send a text message to a group conversation and broadcast to all members via WebSocket.

/// POST /v1/contact-groups/{group_conversation_id}/messages
/// Send a text message to a group conversation and broadcast to all members via WebSocket.
pub async fn send_group_message(
    req: HttpRequest,
    db: web::Data<DbPool>,
    user_map: web::Data<UserConnMap>,
    group_service: web::Data<Arc<ContactGroupService>>,
    path: web::Path<Uuid>,
    body: web::Json<SendMessageRequest>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let group_conv_id = path.into_inner();
    let chat_service = ChatService::new(db.get_ref().clone());

    // 1. Build request pointing at the group conversation
    let mut request = body.into_inner();
    request.group_conversation_id = Some(group_conv_id);
    request.conversation_id = None;
    request.recipient_id = None;

    // 2. Persist message using the polymorphic ChatService
    let message_dto = chat_service
        .send_text_message(user_id, &request)
        .await?;

    // 3. Resolve the contact_group_id from the group_conversation_id
    let group_id: Uuid = sqlx::query_scalar(
        "SELECT contact_group_id FROM group_conversations WHERE id = $1",
    )
    .bind(group_conv_id)
    .fetch_one(db.get_ref())
    .await
    .map_err(|e| AppError::DatabaseError(format!("Group conversation not found: {}", e)))?;

    // 4. Get all member UUIDs and broadcast to everyone except the sender
    let member_ids = chat_service.get_group_member_ids(group_id).await?;

    for recipient_id in member_ids {
        if recipient_id == user_id {
            continue;
        }

        let reply_to_json = message_dto
            .reply_to
            .as_ref()
            .map(|r| serde_json::to_value(r).unwrap_or(serde_json::Value::Null));

        send_chat_message_notification(
            user_map.get_ref(),
            &recipient_id.to_string(),
            WsOutgoingMessage::ChatMessageReceived {
                message_id: message_dto.id.to_string(),
                // In group context, use group_conv_id so clients can route correctly
                conversation_id: group_conv_id.to_string(),
                sender_id: user_id.to_string(),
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

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        message_dto,
        "Group message sent successfully",
    )))
}

/// GET /v1/contact-groups
pub async fn list_user_groups(
    req: HttpRequest,
    group_service: web::Data<Arc<ContactGroupService>>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let groups = group_service.list_user_groups(user_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        groups,
        "Groups fetched successfully",
    )))
}

/// GET /v1/contact-groups/grouped-contacts
pub async fn get_grouped_contacts(
    req: HttpRequest,
    group_service: web::Data<Arc<ContactGroupService>>,
    query: web::Query<crate::models::chat::contact_group::ContactSearchQuery>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let search = query.q.clone();
    let store_id = query.store_id;
    
    let grouped = group_service.get_grouped_contacts(user_id, store_id, search).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        grouped,
        "Grouped contacts fetched successfully",
    )))
}

/// GET /v1/contact-groups/{group_conversation_id}/messages
pub async fn get_group_messages(
    req: HttpRequest,
    group_service: web::Data<Arc<ContactGroupService>>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    let group_conv_id = path.into_inner();
    // Default pagination
    let limit = 50;
    let offset = 0;

    let messages: Vec<crate::models::chat::MessageDto> = group_service
        .get_group_messages(user_id, group_conv_id, limit, offset)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        messages,
        "Group messages fetched successfully",
    )))
}

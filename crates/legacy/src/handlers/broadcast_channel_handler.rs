use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use log::info;
use uuid::Uuid;

use crate::{
    errors::AppError,
    middleware::AuthenticatedUser,
    models::{
        broadcast_channel::{AddMembersRequest, CreateBroadcastChannelRequest, RecordBroadcastRequest},
        response::ApiResponse,
    },
    services::BroadcastChannelService,
};

/// Extract authenticated user ID from request
fn get_user_id(req: &HttpRequest) -> Result<Uuid, AppError> {
    log::info!("🔍 Broadcast channel: Extracting user from request");
    req.extensions()
        .get::<AuthenticatedUser>()
        .map(|u| u.user_id)
        .ok_or_else(|| AppError::AuthenticationError("Unauthorized".into()))
}

/// POST /v1/chat/broadcast-channels
/// Create a new broadcast channel
pub async fn create_channel(
    req: HttpRequest,
    service: web::Data<BroadcastChannelService>,
    body: web::Json<CreateBroadcastChannelRequest>,
) -> Result<HttpResponse, AppError> {
    let owner_id = get_user_id(&req)?;
    
    info!("User {} creating broadcast channel: {}", owner_id, body.name);
    
    let channel_dto = service
        .create_channel(owner_id, body.into_inner())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        channel_dto,
        "Broadcast channel created successfully",
    )))
}

/// GET /v1/chat/broadcast-channels
/// List all broadcast channels for the user
pub async fn list_channels(
    req: HttpRequest,
    service: web::Data<BroadcastChannelService>,
) -> Result<HttpResponse, AppError> {
    let owner_id = get_user_id(&req)?;
    let channels = service.list_channels(owner_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        channels,
        "Broadcast channels retrieved",
    )))
}

/// GET /v1/chat/broadcast-channels/{id}
/// Get a specific broadcast channel with full message history
pub async fn get_channel(
    req: HttpRequest,
    service: web::Data<BroadcastChannelService>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    let owner_id = get_user_id(&req)?;
    let channel_id = path.into_inner();
    
    let channel_dto = service
        .get_channel(channel_id, owner_id, true)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        channel_dto,
        "Broadcast channel retrieved",
    )))
}

/// POST /v1/chat/broadcast-channels/{id}/members
/// Add members to a broadcast channel
pub async fn add_members(
    req: HttpRequest,
    service: web::Data<BroadcastChannelService>,
    path: web::Path<Uuid>,
    body: web::Json<AddMembersRequest>,
) -> Result<HttpResponse, AppError> {
    let owner_id = get_user_id(&req)?;
    let channel_id = path.into_inner();
    
    service
        .add_members(channel_id, owner_id, body.into_inner())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::<()>::success(
        (),
        "Members added successfully",
    )))
}

/// POST /v1/chat/broadcast-channels/{id}/messages
/// Record a broadcast message (after client has fanned out the DMs)
pub async fn record_broadcast(
    req: HttpRequest,
    service: web::Data<BroadcastChannelService>,
    path: web::Path<Uuid>,
    body: web::Json<RecordBroadcastRequest>,
) -> Result<HttpResponse, AppError> {
    let owner_id = get_user_id(&req)?;
    let channel_id = path.into_inner();
    
    info!("Recording broadcast for channel {} by user {}", channel_id, owner_id);
    
    let message_dto = service
        .record_broadcast(channel_id, owner_id, body.into_inner())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        message_dto,
        "Broadcast recorded successfully",
    )))
}

/// DELETE /v1/chat/broadcast-channels/{id}
/// Delete a broadcast channel (soft delete)
pub async fn delete_channel(
    req: HttpRequest,
    service: web::Data<BroadcastChannelService>,
    path: web::Path<Uuid>,
) -> Result<HttpResponse, AppError> {
    let owner_id = get_user_id(&req)?;
    let channel_id = path.into_inner();
    
    service.delete_channel(channel_id, owner_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::<()>::success(
        (),
        "Broadcast channel deleted successfully",
    )))
}

use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use sqlx::PgPool;
use uuid::Uuid;

use crate::config::Config;
use crate::errors::AppError;
use crate::handlers::ws_handler::{send_chat_message_notification, UserConnMap, WsOutgoingMessage};
use crate::middleware::auth::AuthenticatedUser;
use crate::models::chat::{RespondToInstantServiceRequest, SendInstantServiceRequest};
use crate::models::response::ApiResponse;
use crate::services::instant_service_service::InstantServiceService;

pub async fn send_instant_service_chat(
    req: HttpRequest,
    body: web::Json<SendInstantServiceRequest>,
    db: web::Data<PgPool>,
    config: web::Data<Config>,
    user_map: web::Data<UserConnMap>,
) -> Result<HttpResponse, AppError> {
    // Extract authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;
    let user_id = authenticated_user.user_id;

    let request = body.into_inner();
    let recipient_id = request.recipient_id;

    let service = InstantServiceService::new(config.as_ref().clone());
    let (message_dto, instant_service_dto) = 
        service.send_instant_service(&db, user_id, request).await?;

    // Notify recipient via WebSocket
    if let Some(recipient_id) = recipient_id {
        let instant_service_json = serde_json::to_value(&instant_service_dto).unwrap_or(serde_json::Value::Null);
        
        let ws_message = WsOutgoingMessage::InstantServiceSent {
            message_id: message_dto.id.to_string(),
            conversation_id: message_dto.conversation_id.or(message_dto.group_conversation_id).unwrap_or_default().to_string(),
            sender_id: message_dto.sender_id.to_string(),
            sender_name: message_dto.sender_name.clone(),
            sender_full_name: message_dto.sender_full_name.clone(),
            sender_profile_image_url: message_dto.sender_profile_image_url.clone(),
            created_at: message_dto.created_at.to_rfc3339(),
            instant_service: instant_service_json,
        };
        
        send_chat_message_notification(user_map.get_ref(), &recipient_id.to_string(), ws_message);
    }

    let response = ApiResponse::success(
        serde_json::json!({
            "message": message_dto,
            "instant_service": instant_service_dto
        }),
        "Instant service offer sent successfully"
    );
    Ok(HttpResponse::Ok().json(response))
}

pub async fn get_instant_service(
    req: HttpRequest,
    path: web::Path<Uuid>,
    db: web::Data<PgPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    // Extract authenticated user (just to verify)
    let extensions = req.extensions();
    let _ = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    let message_id = path.into_inner();
    let service = InstantServiceService::new(config.as_ref().clone());
    let instant_service = service.get_instant_service_details(&db, message_id).await?;

    let response = ApiResponse::success(instant_service, "Instant service retrieved successfully");
    Ok(HttpResponse::Ok().json(response))
}

pub async fn respond_to_instant_service(
    req: HttpRequest,
    path: web::Path<Uuid>,
    body: web::Json<RespondToInstantServiceRequest>,
    db: web::Data<PgPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    // Extract authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;
    let user_id = authenticated_user.user_id;

    let message_id = path.into_inner();
    let service = InstantServiceService::new(config.as_ref().clone());
    let instant_service = service
        .respond_to_instant_service(&db, message_id, user_id, body.into_inner())
        .await?;

    let response = ApiResponse::success(instant_service, "Response recorded successfully");
    Ok(HttpResponse::Ok().json(response))
}

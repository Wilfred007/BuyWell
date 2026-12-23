//! Handlers for request/send money in chat.

use crate::config::Config;
use crate::db::DbPool;
use crate::errors::AppError;
use crate::handlers::ws_handler::{send_chat_message_notification, UserConnMap, WsOutgoingMessage};
use crate::middleware::AuthenticatedUser;
use crate::models::response::ApiResponse;
use crate::services::auth_service::AuthService;
use crate::services::chat_service::ChatService;
use crate::services::wallet_event_service::WalletEventService;
use crate::services::wallet_service::WalletService;
use crate::services::NotificationService;
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use redis::Client as RedisClient;
use serde::Deserialize;
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Deserialize)]
pub struct RequestMoneyInChatRequest {
    pub recipient_id: Uuid,
    pub amount: f64,
    pub note: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct SendMoneyInChatRequest {
    pub recipient_id: Uuid,
    pub amount: f64,
    pub note: Option<String>,
    pub transaction_pin: String,
}

/// POST /v1/chat/money/request — request money from another user (creates message + payment_request).
pub async fn request_money_in_chat_handler(
    req: HttpRequest,
    db: web::Data<DbPool>,
    user_map: web::Data<UserConnMap>,
    body: web::Json<RequestMoneyInChatRequest>,
) -> Result<HttpResponse, AppError> {
    let sender_id = req
        .extensions()
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Unauthorized".to_string()))?
        .user_id;

    let recipient_id = body.recipient_id;
    if recipient_id == sender_id {
        return Err(AppError::BadRequestError(
            "Cannot request money from yourself".to_string(),
        ));
    }

    if body.amount <= 0.0 {
        return Err(AppError::BadRequestError(
            "Amount must be greater than 0".to_string(),
        ));
    }

    let pool = db.get_ref();
    WalletService::get_wallet_by_user_id(pool, sender_id).await?;
    WalletService::get_wallet_by_user_id(pool, recipient_id).await?;

    let chat_service = ChatService::new(pool.clone());
    let (message_dto, pr) = chat_service
        .create_money_request_message(sender_id, recipient_id, body.amount, body.note.clone())
        .await?;

    let reply_to_json = message_dto
        .reply_to
        .as_ref()
        .map(|r| serde_json::to_value(r).unwrap_or(serde_json::Value::Null));

    let ws_message = WsOutgoingMessage::ChatMessageReceived {
        message_id: message_dto.id.to_string(),
        conversation_id: message_dto.conversation_id.or(message_dto.group_conversation_id).unwrap_or_default().to_string(),
        sender_id: message_dto.sender_id.to_string(),
        sender_name: message_dto.sender_name.clone(),
        sender_full_name: message_dto.sender_full_name.clone(),
        sender_profile_image_url: message_dto.sender_profile_image_url.clone(),
        message_text: message_dto.message_text.clone(),
        message_type: message_dto.message_type.clone(),
        file_name: None,
        file_url: None,
        thumbnail_url: None,
        mime_type: None,
        file_size: None,
        file_duration: None,
        reply_to: reply_to_json,
        is_forwarded: Some(false),
        created_at: message_dto.created_at.to_rfc3339(),
        amount: Some(message_dto.money.as_ref().unwrap().amount),
        payment_request_id: Some(pr.id.to_string()),
        money_status: Some(pr.status.clone()),
        custom_event_type: None,
        custom_payload: None,
    };
    send_chat_message_notification(user_map.get_ref(), &recipient_id.to_string(), ws_message);

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        serde_json::json!({
            "message": message_dto,
            "payment_request_id": pr.id,
        }),
        "Money request sent",
    )))
}

/// POST /v1/chat/money/send — send money to another user (creates payment_request, approves with PIN, creates message).
pub async fn send_money_in_chat_handler(
    req: HttpRequest,
    db: web::Data<DbPool>,
    redis: web::Data<RedisClient>,
    config: web::Data<Config>,
    user_map: web::Data<UserConnMap>,
    wallet_event_service: web::Data<Arc<WalletEventService>>,
    body: web::Json<SendMoneyInChatRequest>,
) -> Result<HttpResponse, AppError> {
    let sender_id = req
        .extensions()
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Unauthorized".to_string()))?
        .user_id;

    let recipient_id = body.recipient_id;
    if recipient_id == sender_id {
        return Err(AppError::BadRequestError(
            "Cannot send money to yourself".to_string(),
        ));
    }

    if body.amount <= 0.0 {
        return Err(AppError::BadRequestError(
            "Amount must be greater than 0".to_string(),
        ));
    }

    let pool = db.get_ref();
    WalletService::get_wallet_by_user_id(pool, sender_id).await?;
    WalletService::get_wallet_by_user_id(pool, recipient_id).await?;

    let auth_service = AuthService::new(pool.clone(), config.get_ref().clone());
    let pin_ok = auth_service
        .verify_transaction_pin(sender_id, body.transaction_pin.clone())
        .await
        .map_err(|e| AppError::BadRequestError(format!("Pin verification failed: {}", e)))?;
    if !pin_ok {
        return Err(AppError::BadRequestError(
            "Invalid transaction pin".to_string(),
        ));
    }

    let chat_service = ChatService::new(pool.clone());
    let conversation = chat_service
        .get_or_create_conversation(sender_id, recipient_id, None)
        .await?;

    let metadata = body.note.clone().map(|n| serde_json::json!({ "note": n }));

    let pr = sqlx::query_as::<_, crate::models::wallet::PaymentRequest>(
        r#"
        INSERT INTO payment_requests (seller_id, buyer_id, amount, metadata, conversation_id)
        VALUES ($1, $2, $3, $4, $5)
        RETURNING *
        "#,
    )
    .bind(recipient_id)
    .bind(sender_id)
    .bind(body.amount)
    .bind(&metadata)
    .bind(conversation.id)
    .fetch_one(pool)
    .await
    .map_err(|e| AppError::DatabaseError(e.to_string()))?;

    let notification_service = NotificationService::new(
        pool.clone(),
        Arc::new(redis.get_ref().clone()),
        config.get_ref().clone(),
    );

    WalletService::execute_payment_request_approval(
        pool,
        &pr,
        wallet_event_service.get_ref(),
        &notification_service,
    )
    .await?;

    let message_dto = chat_service
        .create_money_sent_message(
            conversation.id,
            sender_id,
            body.amount,
            pr.id,
            body.note.clone(),
        )
        .await?;

    let reply_to_json = message_dto
        .reply_to
        .as_ref()
        .map(|r| serde_json::to_value(r).unwrap_or(serde_json::Value::Null));

    let ws_message = WsOutgoingMessage::ChatMessageReceived {
        message_id: message_dto.id.to_string(),
        conversation_id: message_dto.conversation_id.or(message_dto.group_conversation_id).unwrap_or_default().to_string(),
        sender_id: message_dto.sender_id.to_string(),
        sender_name: message_dto.sender_name.clone(),
        sender_full_name: message_dto.sender_full_name.clone(),
        sender_profile_image_url: message_dto.sender_profile_image_url.clone(),
        message_text: message_dto.message_text.clone(),
        message_type: message_dto.message_type.clone(),
        file_name: None,
        file_url: None,
        thumbnail_url: None,
        mime_type: None,
        file_size: None,
        file_duration: None,
        reply_to: reply_to_json,
        is_forwarded: Some(false),
        created_at: message_dto.created_at.to_rfc3339(),
        amount: Some(message_dto.money.as_ref().unwrap().amount),
        payment_request_id: Some(pr.id.to_string()),
        money_status: Some("approved".to_string()),
        custom_event_type: None,
        custom_payload: None,
    };
    send_chat_message_notification(user_map.get_ref(), &recipient_id.to_string(), ws_message);

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        serde_json::json!({
            "message": message_dto,
            "payment_request_id": pr.id,
        }),
        "Money sent",
    )))
}

use crate::config::Config;
use crate::errors::AppError;
use crate::handlers::ws_handler::{send_chat_message_notification, UserConnMap, WsOutgoingMessage};
use crate::middleware::auth::AuthenticatedUser;
use crate::models::chat::{
    MarkInstantProductConvertedRequest, RespondToInstantProductRequest, SendInstantProductRequest,
};
use crate::models::response::ApiResponse;
use crate::services::call_service::CallService;
use crate::services::instant_product_service::InstantProductService;
use crate::services::product_service::ProductService;
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use sqlx::PgPool;
use std::sync::Arc;
use uuid::Uuid;
use validator::Validate;

/// Send instant product message in chat
pub async fn send_instant_product_chat(
    req: HttpRequest,
    body: web::Json<SendInstantProductRequest>,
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

    // Validate request
    let request = body.into_inner();
    request.validate()?;

    // Ensure source is chat (no call_id for chat context)
    if request.call_id.is_some() {
        return Err(AppError::BadRequestError(
            "call_id should not be provided for chat instant products".to_string(),
        ));
    }

    let recipient_id = request.recipient_id;

    // Send instant product
    let service = InstantProductService::new(config.as_ref().clone());
    let (message_dto, instant_product_dto) =
        service.send_instant_product(&db, user_id, request).await?;

    // Notify recipient via WebSocket with dedicated instant-product event (full payload so UI can render without extra GET)
    if let Some(recipient_id) = recipient_id {
        let instant_product_json =
            serde_json::to_value(&instant_product_dto).unwrap_or(serde_json::Value::Null);
        let ws_message = WsOutgoingMessage::InstantProductSent {
            message_id: message_dto.id.to_string(),
            conversation_id: message_dto.conversation_id.or(message_dto.group_conversation_id).unwrap_or_default().to_string(),
            sender_id: message_dto.sender_id.to_string(),
            sender_name: message_dto.sender_name.clone(),
            sender_full_name: message_dto.sender_full_name.clone(),
            sender_profile_image_url: message_dto.sender_profile_image_url.clone(),
            created_at: message_dto.created_at.to_rfc3339(),
            instant_product: instant_product_json,
        };
        send_chat_message_notification(user_map.get_ref(), &recipient_id.to_string(), ws_message);
    }

    let response = ApiResponse::success(
        serde_json::json!({
            "message": message_dto,
            "instant_product": instant_product_dto
        }),
        "Instant product sent successfully",
    );

    Ok(HttpResponse::Ok().json(response))
}

/// Send instant product message in call
pub async fn send_instant_product_call(
    req: HttpRequest,
    body: web::Json<SendInstantProductRequest>,
    db: web::Data<PgPool>,
    config: web::Data<Config>,
    call_service: web::Data<Arc<CallService>>,
    user_map: web::Data<UserConnMap>,
) -> Result<HttpResponse, AppError> {
    // Extract authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;
    let user_id = authenticated_user.user_id;

    // Parse request
    let mut request = body.into_inner();
    let is_existing_product_mode = request.existing_product_id.is_some();

    // Only validate the full payload when we're creating a new instant product.
    // For existing_product_id mode, product_name/price/etc. may be omitted in the payload.
    if !is_existing_product_mode {
        request.validate()?;
    }

    // Resolve call_id: require either call_id or channel_id.
    // If call_id is provided directly, validate that it refers to an existing call
    // that the current user participates in, so we fail fast with a clear error
    // instead of a low-level foreign key violation later.
    let call_id = if let Some(id) = request.call_id {
        let call_record = call_service.get_call_by_id(id).await.map_err(|_| {
            AppError::ValidationError(format!("Invalid call_id: {} (no matching call found)", id))
        })?;

        let caller_uuid = Uuid::parse_str(&call_record.caller_id)
            .map_err(|_| AppError::BadRequestError("Invalid caller_id in call".to_string()))?;
        let callee_uuid = Uuid::parse_str(&call_record.callee_id)
            .map_err(|_| AppError::BadRequestError("Invalid callee_id in call".to_string()))?;
        if user_id != caller_uuid && user_id != callee_uuid {
            return Err(AppError::ForbiddenError(
                "You are not a participant in this call".to_string(),
            ));
        }

        Some(call_record.id)
    } else if let Some(ref channel_id) = request.channel_id {
        let channel_id = channel_id.trim();
        if channel_id.is_empty() {
            return Err(AppError::BadRequestError(
                "channel_id is required for call instant products when call_id is not provided"
                    .to_string(),
            ));
        }
        let call_record = call_service.get_call_by_channel_id(channel_id).await?;
        // Verify user is a participant (caller or callee)
        let caller_uuid = Uuid::parse_str(&call_record.caller_id)
            .map_err(|_| AppError::BadRequestError("Invalid caller_id in call".to_string()))?;
        let callee_uuid = Uuid::parse_str(&call_record.callee_id)
            .map_err(|_| AppError::BadRequestError("Invalid callee_id in call".to_string()))?;
        if user_id != caller_uuid && user_id != callee_uuid {
            return Err(AppError::ForbiddenError(
                "You are not a participant in this call".to_string(),
            ));
        }
        Some(call_record.id)
    } else {
        return Err(AppError::BadRequestError(
            "call_id or channel_id is required for call instant products".to_string(),
        ));
    };

    request.call_id = call_id;

    let recipient_id = request.recipient_id;

    // Branch 1: send existing catalog product by ID (no instant_product_messages row)
    if is_existing_product_mode {
        let product_id = request.existing_product_id.ok_or_else(|| {
            AppError::BadRequestError("existing_product_id is required".to_string())
        })?;

        let recipient_id = recipient_id.ok_or_else(|| {
            AppError::BadRequestError(
                "recipient_id is required when sending existing product in call".to_string(),
            )
        })?;

        let resolved_call_id = call_id.ok_or_else(|| {
            AppError::InternalServerError(
                "call_id should be resolved for call instant product".to_string(),
            )
        })?;

        // Fetch full product details (including extras/complimentary groups) from products-related tables,
        // plus images so the in-call UI can render product photos directly from the WebSocket payload.
        let product_with_images = ProductService::get_product_with_images(&db, product_id).await?;

        // Shape the WebSocket payload so `product` contains core fields + primary image and images list.
        let primary_image_url = product_with_images
            .images
            .get(0)
            .map(|img| img.url.clone());
        let images_json: Vec<serde_json::Value> = product_with_images
            .images
            .iter()
            .map(|img| {
                serde_json::json!({
                    "url": img.url,
                })
            })
            .collect();

        let p = &product_with_images.product;
        let product_json = serde_json::json!({
            "id": p.id,
            "store_id": p.store_id,
            "product_name": p.product_name,
            "price": p.price,
            "category_id": p.category_id,
            "category_name": p.category_name,
            "status": p.status,
            "quantity": p.quantity,
            "description": p.description,
            "complimentary_groups": p.complimentary_groups,
            "extras_groups": p.extras_groups,
            "created_at": p.created_at,
            "updated_at": p.updated_at,
            "image_url": primary_image_url,
            "images": images_json,
        });

        // Send WebSocket event directly – no instant_product_messages insert
        let ws_message = WsOutgoingMessage::ProductSentInCall {
            call_id: resolved_call_id.to_string(),
            sender_id: user_id.to_string(),
            sender_name: None,
            sender_full_name: None,
            sender_profile_image_url: None,
            recipient_id: Some(recipient_id.to_string()),
            product: product_json,
        };

        send_chat_message_notification(user_map.get_ref(), &recipient_id.to_string(), ws_message);

        let response = ApiResponse::success(product_with_images, "Product sent successfully via call");

        return Ok(HttpResponse::Ok().json(response));
    }

    // Branch 2: classic instant product flow (create + store, then send)
    let service = InstantProductService::new(config.as_ref().clone());
    let (message_dto, instant_product_dto) =
        service.send_instant_product(&db, user_id, request).await?;

    // Notify recipient via WebSocket with dedicated instant-product event (full payload so UI can render without extra GET)
    if let Some(recipient_id) = recipient_id {
        let instant_product_json =
            serde_json::to_value(&instant_product_dto).unwrap_or(serde_json::Value::Null);
        let ws_message = WsOutgoingMessage::InstantProductSent {
            message_id: message_dto.id.to_string(),
            conversation_id: message_dto.conversation_id.or(message_dto.group_conversation_id).unwrap_or_default().to_string(),
            sender_id: message_dto.sender_id.to_string(),
            sender_name: message_dto.sender_name.clone(),
            sender_full_name: message_dto.sender_full_name.clone(),
            sender_profile_image_url: message_dto.sender_profile_image_url.clone(),
            created_at: message_dto.created_at.to_rfc3339(),
            instant_product: instant_product_json,
        };
        send_chat_message_notification(user_map.get_ref(), &recipient_id.to_string(), ws_message);
    }

    let response = ApiResponse::success(
        serde_json::json!({
            "message": message_dto,
            "instant_product": instant_product_dto
        }),
        "Instant product sent successfully",
    );

    Ok(HttpResponse::Ok().json(response))
}

/// Get instant product details
pub async fn get_instant_product(
    req: HttpRequest,
    path: web::Path<Uuid>,
    db: web::Data<PgPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    // Extract authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    let message_id = path.into_inner();

    // Get instant product details
    let service = InstantProductService::new(config.as_ref().clone());
    let instant_product = service.get_instant_product_details(&db, message_id).await?;

    let response = ApiResponse::success(instant_product, "Instant product retrieved successfully");

    Ok(HttpResponse::Ok().json(response))
}

/// Respond to instant product (accept or reject)
pub async fn respond_to_instant_product(
    req: HttpRequest,
    path: web::Path<Uuid>,
    body: web::Json<RespondToInstantProductRequest>,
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

    // Validate request
    let request = body.into_inner();
    request.validate()?;

    // Respond to instant product
    let service = InstantProductService::new(config.as_ref().clone());
    let instant_product = service
        .respond_to_instant_product(&db, message_id, user_id, request)
        .await?;

    let response = ApiResponse::success(instant_product, "Response recorded successfully");

    Ok(HttpResponse::Ok().json(response))
}

/// Convert instant product to permanent product
pub async fn convert_to_permanent(
    req: HttpRequest,
    path: web::Path<Uuid>,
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

    // Convert to permanent product
    let service = InstantProductService::new(config.as_ref().clone());
    let product_id = service
        .convert_to_permanent_product(&db, message_id, user_id)
        .await?;

    let response = ApiResponse::success(
        serde_json::json!({
            "product_id": product_id,
            "message": "Instant product converted to permanent product"
        }),
        "Conversion successful",
    );

    Ok(HttpResponse::Ok().json(response))
}

/// Mark instant product as converted to sale
pub async fn mark_as_converted(
    req: HttpRequest,
    path: web::Path<Uuid>,
    body: web::Json<MarkInstantProductConvertedRequest>,
    db: web::Data<PgPool>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    // Extract authenticated user
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;

    let instant_product_id = path.into_inner();
    let request = body.into_inner();

    // Mark as converted
    let service = InstantProductService::new(config.as_ref().clone());
    service
        .mark_as_converted(&db, instant_product_id, request)
        .await?;

    let response =
        ApiResponse::success(serde_json::json!({}), "Instant product marked as converted");

    Ok(HttpResponse::Ok().json(response))
}

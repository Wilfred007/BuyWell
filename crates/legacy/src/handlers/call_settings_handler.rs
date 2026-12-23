use crate::{
    config::Config,
    errors::AppError,
    middleware::auth::AuthenticatedUser,
    models::{
        call::{
            call_queue::CancelQueuedCallRequest,
            call_routing::{
                AddCallRoutingRuleRequest, DeleteCallRoutingRuleRequest,
                UpdateCallRoutingSettingsRequest,
            },
            call_settings::{
                CallScheduleSlotDto, ToggleCallMuteRequest, UpdateCallSettingsRequest,
            },
        },
        response::ApiResponse,
    },
    services::{
        call_queue_service::CallQueueService, call_routing_service::CallRoutingService,
        call_settings_service::CallSettingsService,
    },
};
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use log::info;
use sqlx::{Pool, Postgres};
use uuid::Uuid;

pub async fn get_call_settings(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    info!(
        "Call settings get request received for user_id: {}",
        user_id
    );

    let call_settings_service =
        CallSettingsService::new(pool.get_ref().clone(), config.get_ref().clone());

    let call_settings = call_settings_service.get_call_settings(user_id).await?;

    if let Some(settings) = call_settings {
        Ok(HttpResponse::Ok().json(ApiResponse::success(
            settings,
            "Call settings retrieved successfully",
        )))
    } else {
        Ok(HttpResponse::Ok().json(ApiResponse::success(
            serde_json::json!(null),
            "No call settings found",
        )))
    }
}

pub async fn update_call_settings(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<UpdateCallSettingsRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    info!(
        "Call settings update request received for user_id: {}",
        user_id
    );

    let call_settings_service =
        CallSettingsService::new(pool.get_ref().clone(), config.get_ref().clone());

    let updated_settings = call_settings_service
        .update_call_settings(user_id, payload.into_inner())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        updated_settings,
        "Call settings updated successfully",
    )))
}

pub async fn get_schedule_slots(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    info!(
        "Schedule slots get request received for user_id: {}",
        user_id
    );

    let call_settings_service =
        CallSettingsService::new(pool.get_ref().clone(), config.get_ref().clone());

    let call_settings = call_settings_service.get_call_settings(user_id).await?;

    if let Some(settings) = call_settings {
        Ok(HttpResponse::Ok().json(ApiResponse::success(
            settings.schedule_slots,
            "Schedule slots retrieved successfully",
        )))
    } else {
        Ok(HttpResponse::Ok().json(ApiResponse::success(
            Vec::<CallScheduleSlotDto>::new(),
            "No schedule slots found",
        )))
    }
}

pub async fn toggle_call_mute(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<ToggleCallMuteRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    let muted = payload.into_inner().muted;

    info!(
        "Toggle call mute request received for user_id: {}, muted: {}",
        user_id, muted
    );

    let call_settings_service =
        CallSettingsService::new(pool.get_ref().clone(), config.get_ref().clone());

    // Create update request with only calls_muted field
    let update_request = UpdateCallSettingsRequest {
        queue_enabled: None,
        availability_mode: None,
        calls_muted: Some(muted),
        call_waiting_enabled: None,
        max_queue_size: None,
        queue_timeout_seconds: None,
        offline_calls_enabled: None,
        schedule_slots: None,
    };

    let updated_settings = call_settings_service
        .update_call_settings(user_id, update_request)
        .await?;

    let message = if muted {
        "Calls muted successfully"
    } else {
        "Calls unmuted successfully"
    };

    Ok(HttpResponse::Ok().json(ApiResponse::success(updated_settings, message)))
}

/// GET /api/v1/call-settings/routing?store_id={uuid}
/// Get all routing rules for a store
pub async fn get_call_routing_settings(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    query: web::Query<std::collections::HashMap<String, String>>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let _user_id = authenticated_user.user_id;

    let store_id_str = query.get("store_id").ok_or_else(|| {
        AppError::ValidationError("store_id query parameter is required".to_string())
    })?;

    let store_id = Uuid::parse_str(store_id_str)
        .map_err(|_| AppError::ValidationError("Invalid store_id format".to_string()))?;

    info!(
        "Get call routing settings request received for store_id: {}",
        store_id
    );

    let call_routing_service =
        CallRoutingService::new(pool.get_ref().clone(), config.get_ref().clone());

    let routing_settings = call_routing_service.get_routing_settings(store_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        routing_settings,
        "Call routing settings retrieved successfully",
    )))
}

/// PUT /api/v1/call-settings/routing
/// Update routing settings (full replace strategy)
pub async fn update_call_routing_settings(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<UpdateCallRoutingSettingsRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    info!(
        "Update call routing settings request received for store_id: {} by user_id: {}",
        payload.store_id, user_id
    );

    let call_routing_service =
        CallRoutingService::new(pool.get_ref().clone(), config.get_ref().clone());

    let updated_settings = call_routing_service
        .update_routing_settings(user_id, payload.into_inner())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        updated_settings,
        "Call routing settings updated successfully",
    )))
}

/// POST /api/v1/call-settings/routing/add
/// Add a single routing rule
pub async fn add_call_routing_rule(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<AddCallRoutingRuleRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    info!(
        "Add call routing rule request received for store_id: {} by user_id: {}",
        payload.store_id, user_id
    );

    let call_routing_service =
        CallRoutingService::new(pool.get_ref().clone(), config.get_ref().clone());

    let routing_rule = call_routing_service
        .add_routing_rule(user_id, payload.into_inner())
        .await?;

    Ok(HttpResponse::Created().json(ApiResponse::success(
        routing_rule,
        "Call routing rule added successfully",
    )))
}

/// DELETE /api/v1/call-settings/routing
/// Delete routing rules
pub async fn delete_call_routing_rule(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<DeleteCallRoutingRuleRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    info!(
        "Delete call routing rule request received for store_id: {} by user_id: {}",
        payload.store_id, user_id
    );

    let call_routing_service =
        CallRoutingService::new(pool.get_ref().clone(), config.get_ref().clone());

    call_routing_service
        .delete_routing_rule(user_id, payload.into_inner())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        serde_json::json!(null),
        "Call routing rule deleted successfully",
    )))
}

/// GET /api/v1/call-settings/queue?store_id={uuid}
/// Get current queue for a store (for store owners)
pub async fn get_store_queue(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    query: web::Query<std::collections::HashMap<String, String>>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let _user_id = authenticated_user.user_id;

    let store_id_str = query.get("store_id").ok_or_else(|| {
        AppError::ValidationError("store_id query parameter is required".to_string())
    })?;

    let store_id = Uuid::parse_str(store_id_str)
        .map_err(|_| AppError::ValidationError("Invalid store_id format".to_string()))?;

    info!(
        "Get store queue request received for store_id: {}",
        store_id
    );

    let call_queue_service =
        CallQueueService::new(pool.get_ref().clone(), config.get_ref().clone());

    let queue = call_queue_service.get_store_queue(store_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        queue,
        "Store queue retrieved successfully",
    )))
}

/// DELETE /api/v1/call-settings/queue
/// Cancel a queued call (when caller hangs up)
pub async fn cancel_queued_call(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    payload: web::Json<CancelQueuedCallRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    info!(
        "Cancel queued call request received for queue_id: {} by user_id: {}",
        payload.queue_id, user_id
    );

    let call_queue_service =
        CallQueueService::new(pool.get_ref().clone(), config.get_ref().clone());

    call_queue_service
        .cancel_queued_call(payload.queue_id, &user_id.to_string())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        serde_json::json!(null),
        "Queued call cancelled successfully",
    )))
}

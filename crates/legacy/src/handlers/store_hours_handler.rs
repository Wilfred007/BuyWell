use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use log::info;
use serde_json::json;

use crate::{
    errors::AppError,
    middleware::auth::AuthenticatedUser,
    models::{response::ApiResponse, store::store_hours::UpdateStoreHoursRequest},
    services::store_hours_service::StoreHoursService,
};

/// GET /api/v1/stores/{store_id}/hours
/// Get store hours settings
pub async fn get_store_hours(
    store_id: web::Path<uuid::Uuid>,
    store_hours_service: web::Data<StoreHoursService>,
) -> Result<HttpResponse, AppError> {
    info!("Fetching store hours for store: {}", store_id);

    let store_hours = store_hours_service.get_store_hours(*store_id).await?;

    match store_hours {
        Some(hours) => Ok(HttpResponse::Ok().json(ApiResponse::success(
            hours,
            "Store hours retrieved successfully",
        ))),
        None => Ok(HttpResponse::Ok().json(ApiResponse::success(
            json!({
                "hours_enabled": false,
                "message": "No store hours configured"
            }),
            "No store hours configured",
        ))),
    }
}

/// PUT /api/v1/stores/{store_id}/hours
/// Update store hours settings
pub async fn update_store_hours(
    req: HttpRequest,
    store_id: web::Path<uuid::Uuid>,
    payload: web::Json<UpdateStoreHoursRequest>,
    store_hours_service: web::Data<StoreHoursService>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user from request extensions
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required".to_string()))?;
    let user_id = authenticated_user.user_id;

    info!(
        "User {} updating store hours for store: {}",
        user_id, store_id
    );

    let updated_hours = store_hours_service
        .update_store_hours(*store_id, user_id, payload.into_inner())
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        updated_hours,
        "Store hours updated successfully",
    )))
}

/// GET /api/v1/stores/{store_id}/hours/status
/// Check if store is currently open
pub async fn get_store_status(
    store_id: web::Path<uuid::Uuid>,
    store_hours_service: web::Data<StoreHoursService>,
) -> Result<HttpResponse, AppError> {
    info!("Checking open status for store: {}", store_id);

    let is_open = store_hours_service.is_store_open_now(*store_id).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        json!({
            "is_open": is_open,
            "store_id": *store_id
        }),
        "Store status retrieved successfully",
    )))
}

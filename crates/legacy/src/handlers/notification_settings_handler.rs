use crate::errors::AppError;
use crate::middleware::auth::AuthenticatedUser;
use crate::models::store::notification_settings::UpdateNotificationSettingsRequest;
use crate::services::NotificationSettingsService;
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use std::sync::Arc;

/// Get notification settings for the authenticated user
pub async fn get_notification_settings(
    req: HttpRequest,
    settings_service: web::Data<Arc<NotificationSettingsService>>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("User not authenticated".to_string()))?;

    let settings = settings_service.get_settings(user.user_id).await?;

    Ok(HttpResponse::Ok().json(settings))
}

/// Update notification settings for the authenticated user
pub async fn update_notification_settings(
    req: HttpRequest,
    settings_service: web::Data<Arc<NotificationSettingsService>>,
    payload: web::Json<UpdateNotificationSettingsRequest>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("User not authenticated".to_string()))?;

    let settings = settings_service
        .update_settings(user.user_id, payload.into_inner())
        .await?;

    Ok(HttpResponse::Ok().json(settings))
}

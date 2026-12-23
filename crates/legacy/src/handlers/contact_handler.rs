use crate::errors::AppError;
use crate::middleware::auth::AuthenticatedUser;
use crate::models::contact::{
    CheckContactRequest, ContactSyncRequest, UpdateContactSettingsRequest,
};
use crate::models::response::ApiResponse;
use crate::services::ContactMatchingService;
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use log::error;
use std::sync::Arc;

/// Extract user ID from authenticated request
fn extract_user_id(req: &HttpRequest) -> Result<uuid::Uuid, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Unauthorized".to_string()))?;
    Ok(authenticated_user.user_id)
}

/// Sync contacts and find matches
pub async fn sync_contacts(
    req: HttpRequest,
    body: web::Json<ContactSyncRequest>,
    service: web::Data<Arc<ContactMatchingService>>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    if body.contacts.is_empty() {
        return Ok(HttpResponse::BadRequest()
            .json(ApiResponse::<()>::error("Contacts list cannot be empty")));
    }

    // Limit batch size to prevent abuse
    const MAX_CONTACTS: usize = 1000;
    if body.contacts.len() > MAX_CONTACTS {
        return Ok(
            HttpResponse::BadRequest().json(ApiResponse::<()>::error(&format!(
                "Maximum {} contacts allowed per request",
                MAX_CONTACTS
            ))),
        );
    }

    match service.sync_contacts(user_id, body.contacts.clone()).await {
        Ok(response) => Ok(HttpResponse::Ok().json(ApiResponse::success(
            response,
            "Contacts synced successfully",
        ))),
        Err(AppError::RateLimitExceededError(msg)) => {
            Ok(HttpResponse::TooManyRequests().json(ApiResponse::<()>::error(&msg)))
        }
        Err(e) => {
            error!("Failed to sync contacts: {}", e);
            Err(e)
        }
    }
}

/// Check if a single contact is registered
pub async fn check_contact(
    req: HttpRequest,
    body: web::Json<CheckContactRequest>,
    service: web::Data<Arc<ContactMatchingService>>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    match service.check_contact(user_id, &body.phone_number).await {
        Ok(response) => Ok(HttpResponse::Ok().json(ApiResponse::success(
            response,
            "Contact checked successfully",
        ))),
        Err(e) => {
            error!("Failed to check contact: {}", e);
            Err(e)
        }
    }
}

/// Get user's contact privacy settings
pub async fn get_contact_settings(
    req: HttpRequest,
    service: web::Data<Arc<ContactMatchingService>>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    match service.get_contact_settings(user_id).await {
        Ok(settings) => Ok(HttpResponse::Ok().json(ApiResponse::success(
            settings,
            "Contact settings retrieved successfully",
        ))),
        Err(e) => {
            error!("Failed to get contact settings: {}", e);
            Err(e)
        }
    }
}

/// Update user's contact privacy settings
pub async fn update_contact_settings(
    req: HttpRequest,
    body: web::Json<UpdateContactSettingsRequest>,
    service: web::Data<Arc<ContactMatchingService>>,
) -> Result<HttpResponse, AppError> {
    let user_id = extract_user_id(&req)?;
    match service
        .update_contact_settings(user_id, body.into_inner())
        .await
    {
        Ok(settings) => Ok(HttpResponse::Ok().json(ApiResponse::success(
            settings,
            "Contact settings updated successfully",
        ))),
        Err(e) => {
            error!("Failed to update contact settings: {}", e);
            Err(e)
        }
    }
}

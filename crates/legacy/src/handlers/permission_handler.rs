use crate::{
    errors::AppError, middleware::auth::AuthenticatedUser,
    services::permission_service::PermissionService,
};
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse, Result};
use serde::Deserialize;
use uuid::Uuid;

#[derive(Deserialize)]
pub struct UserPermissionsQuery {
    store_id: Uuid,
    user_id: Option<Uuid>,
}

#[derive(Deserialize)]
pub struct CheckPermissionQuery {
    store_id: Uuid,
    permission: String,
}

#[derive(Deserialize)]
pub struct DefaultPermissionsQuery {
    permission_level: String,
}

/// GET /api/v1/permissions/user?store_id={uuid}&user_id={uuid}
/// Get user permissions for a store
pub async fn get_user_permissions(
    req: HttpRequest,
    query: web::Query<UserPermissionsQuery>,
    permission_service: web::Data<PermissionService>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user from request extensions
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    let target_user_id = query.user_id.unwrap_or(user_id);

    let permissions = permission_service
        .get_user_permissions(target_user_id, query.store_id)
        .await?;

    Ok(HttpResponse::Ok().json(serde_json::json!({
        "success": true,
        "data": {
            "user_id": target_user_id,
            "store_id": query.store_id,
            "permissions": permissions
        }
    })))
}

/// GET /api/v1/permissions/check?store_id={uuid}&permission={string}
/// Check if user has specific permission
pub async fn check_permission(
    req: HttpRequest,
    query: web::Query<CheckPermissionQuery>,
    permission_service: web::Data<PermissionService>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user from request extensions
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    let has_permission = permission_service
        .has_permission(user_id, query.store_id, &query.permission)
        .await?;

    Ok(HttpResponse::Ok().json(serde_json::json!({
        "success": true,
        "data": {
            "has_permission": has_permission,
            "permission": query.permission,
            "store_id": query.store_id
        }
    })))
}

/// GET /api/v1/permissions/defaults?permission_level={string}
/// Get default permissions for a permission level
pub async fn get_default_permissions(
    query: web::Query<DefaultPermissionsQuery>,
    permission_service: web::Data<PermissionService>,
) -> Result<HttpResponse, AppError> {
    let permissions = permission_service.get_default_permissions(&query.permission_level);

    Ok(HttpResponse::Ok().json(serde_json::json!({
        "success": true,
        "data": {
            "permission_level": query.permission_level,
            "permissions": permissions
        }
    })))
}

/// DELETE /api/v1/permissions/cache
/// Clear permission cache (admin only)
pub async fn clear_permission_cache(
    req: HttpRequest,
    permission_service: web::Data<PermissionService>,
) -> Result<HttpResponse, AppError> {
    // Get authenticated user from request extensions
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let _user_id = authenticated_user.user_id;

    // TODO: Add admin check
    permission_service.clear_permission_cache().await;

    Ok(HttpResponse::Ok().json(serde_json::json!({
        "success": true,
        "message": "Permission cache cleared successfully"
    })))
}

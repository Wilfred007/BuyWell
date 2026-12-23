use crate::{
    config::Config, errors::AppError, middleware::auth::AuthenticatedUser,
    models::response::ApiResponse, models::store::AuditLogQuery, services::AuditService,
};
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use chrono::{DateTime, Utc};
use serde::Deserialize;
use sqlx::{Pool, Postgres};
use uuid::Uuid;

#[derive(Debug, Deserialize)]
pub struct UserAuditLogQuery {
    pub store_id: Option<Uuid>,
    pub action_type: Option<String>,
    pub start_date: Option<DateTime<Utc>>,
    pub end_date: Option<DateTime<Utc>>,
    pub page: Option<i32>,
    pub limit: Option<i32>,
}

#[derive(Debug, Deserialize)]
pub struct ExportQuery {
    pub start_date: Option<DateTime<Utc>>,
    pub end_date: Option<DateTime<Utc>>,
    pub format: Option<String>,
}

pub async fn get_store_audit_logs(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<(Uuid,)>,
    query: web::Query<AuditLogQuery>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;
    let store_id = path.into_inner().0;

    let audit_service = AuditService::new(pool.get_ref().clone(), config.get_ref().clone());

    // Create AuditLogQuery with the store_id from path and other parameters from query
    let audit_query = AuditLogQuery {
        store_id: Some(store_id),
        user_id: query.user_id,
        action: query.action.clone(),
        resource_type: query.resource_type.clone(),
        start_date: query.start_date,
        end_date: query.end_date,
        limit: query.limit,
        offset: query.offset,
    };

    let logs = audit_service.get_audit_logs(user_id, audit_query).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        logs,
        "Audit logs retrieved successfully",
    )))
}

pub async fn get_user_audit_logs(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    query: web::Query<UserAuditLogQuery>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    let audit_service = AuditService::new(pool.get_ref().clone(), config.get_ref().clone());

    let audit_query = AuditLogQuery {
        store_id: query.store_id, // Use from query parameter
        user_id: Some(user_id),
        action: query.action_type.clone(),
        resource_type: None,
        start_date: query.start_date,
        end_date: query.end_date,
        limit: query.limit.map(|l| l as i64),
        offset: query
            .page
            .map(|p| ((p - 1) * query.limit.unwrap_or(50)) as i64),
    };

    let logs = audit_service.get_audit_logs(user_id, audit_query).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        logs,
        "User audit logs retrieved successfully",
    )))
}

pub async fn export_audit_logs(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    config: web::Data<Config>,
    path: web::Path<(Uuid,)>,
    query: web::Query<ExportQuery>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;
    let store_id = path.into_inner().0;

    let audit_service = AuditService::new(pool.get_ref().clone(), config.get_ref().clone());

    // Create an AuditLogQuery for the export
    let audit_query = AuditLogQuery {
        store_id: Some(store_id),
        user_id: Some(user_id),
        action: None,
        resource_type: None,
        start_date: query.start_date,
        end_date: query.end_date,
        limit: Some(1000), // Large limit for export
        offset: Some(0),
    };

    // Use the existing get_audit_logs method instead of the non-existent export_audit_logs
    let export_data = audit_service.get_audit_logs(user_id, audit_query).await?;

    let content_type = match query.format.as_deref().unwrap_or("json") {
        "csv" => "text/csv",
        _ => "application/json",
    };

    Ok(HttpResponse::Ok()
        .content_type(content_type)
        .json(ApiResponse::success(
            export_data,
            "Audit logs exported successfully",
        )))
}

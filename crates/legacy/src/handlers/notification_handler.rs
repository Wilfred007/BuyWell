use crate::{
    config::Config,
    errors::AppError,
    middleware::auth::AuthenticatedUser,
    models::{
        response::ApiResponse,
        store::notification::{
            MarkAsReadRequest, NotificationQuery as ModelNotificationQuery, NotificationType,
        },
    },
    services::NotificationService,
};
use actix_web::{web, HttpMessage, HttpRequest, HttpResponse};
use redis::Client as RedisClient;
use serde::Deserialize;
use sqlx::{Pool, Postgres};
use std::sync::Arc;
use uuid::Uuid;

#[derive(Debug, Deserialize)]
pub struct NotificationQuery {
    pub store_id: Option<Uuid>,
    pub notification_type: Option<NotificationType>,
    pub is_read: Option<bool>,
    pub page: Option<i32>,
    pub limit: Option<i32>,
}

pub async fn get_notifications(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    redis_client: web::Data<RedisClient>,
    config: web::Data<Config>,
    query: web::Query<NotificationQuery>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;

    let notification_service = NotificationService::new(
        pool.get_ref().clone(),
        Arc::new(redis_client.get_ref().clone()),
        config.get_ref().clone(),
    );

    // Convert handler query to model query
    let page = query.page.unwrap_or(1);
    let limit = query.limit.unwrap_or(50);
    let offset = (page - 1) * limit;

    let notification_query = ModelNotificationQuery {
        user_id: Some(user_id),
        store_id: query.store_id,
        notification_type: query.notification_type.as_ref().map(|t| format!("{:?}", t)),
        is_read: query.is_read,
        limit: Some(limit as i64),
        offset: Some(offset as i64),
    };

    let notifications = notification_service
        .get_notifications(user_id, notification_query)
        .await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success(
        notifications,
        "Notifications retrieved successfully",
    )))
}

pub async fn mark_notification_read(
    req: HttpRequest,
    pool: web::Data<Pool<Postgres>>,
    redis_client: web::Data<RedisClient>,
    config: web::Data<Config>,
    path: web::Path<(Uuid,)>,
) -> Result<HttpResponse, AppError> {
    let extensions = req.extensions();
    let authenticated_user = extensions
        .get::<AuthenticatedUser>()
        .ok_or_else(|| AppError::AuthenticationError("Authentication required.".to_string()))?;
    let user_id = authenticated_user.user_id;
    let notification_id = path.into_inner().0;

    let notification_service = NotificationService::new(
        pool.get_ref().clone(),
        Arc::new(redis_client.get_ref().clone()),
        config.get_ref().clone(),
    );

    let request = MarkAsReadRequest {
        notification_ids: vec![notification_id],
    };

    notification_service.mark_as_read(user_id, request).await?;

    Ok(HttpResponse::Ok().json(ApiResponse::success((), "Notification marked as read")))
}

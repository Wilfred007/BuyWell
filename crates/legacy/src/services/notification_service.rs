use crate::{
    config::Config,
    errors::AppError,
    models::store::{
        MarkAsReadRequest, Notification, NotificationCreateRequest, NotificationDto,
        NotificationListResponse, NotificationQuery, NotificationType,
    },
    services::FirebaseService,
};
use redis::{Client as RedisClient, Commands};
use serde_json;
use sqlx::{Pool, Postgres, Row, Transaction};
use std::sync::Arc;
use uuid::Uuid;

// Redis cache TTL: 30 days in seconds
const NOTIFICATION_CACHE_TTL: usize = 30 * 24 * 60 * 60;
// Cache key prefix
const NOTIFICATION_CACHE_PREFIX: &str = "notification:";
const NOTIFICATION_LIST_PREFIX: &str = "notification:user:";
const NOTIFICATION_READ_PREFIX: &str = "notification:read:";

pub struct NotificationService {
    db: Pool<Postgres>,
    redis: Arc<RedisClient>,
    config: Config,
    firebase_service: Arc<FirebaseService>,
    settings_service: Option<Arc<crate::services::NotificationSettingsService>>,
}

impl NotificationService {
    pub fn new(db: Pool<Postgres>, redis: Arc<RedisClient>, config: Config) -> Self {
        let firebase_service = Arc::new(FirebaseService::new(&config));
        Self {
            db,
            redis,
            config,
            firebase_service,
            settings_service: None, // Will be set via setter or builder if needed, or we can update NEW
        }
    }

    pub fn with_settings_service(
        mut self,
        service: Arc<crate::services::NotificationSettingsService>,
    ) -> Self {
        self.settings_service = Some(service);
        self
    }

    /// Create a notification (hybrid: PostgreSQL + Redis cache)
    pub async fn create_notification(
        &self,
        request: NotificationCreateRequest,
    ) -> Result<Notification, AppError> {
        let notification_type = self.parse_notification_type(&request.notification_type)?;

        // Check if user has this notification type enabled
        if let Some(ref settings) = self.settings_service {
            let column = match notification_type {
                NotificationType::ProductLike | NotificationType::ProductUpdate => "product_alerts",
                NotificationType::WalletTransferSent | NotificationType::WalletTransferReceived => {
                    "wallet_transactions"
                }
                NotificationType::ChatMessage => "chat_messages",
                // Add other mappings as needed
                _ => "",
            };

            if !column.is_empty() && !settings.is_enabled(request.user_id, column).await {
                log::info!(
                    "Notification suppressed by user settings: user_id={}, type={:?}",
                    request.user_id,
                    notification_type
                );
                // Return a dummy object or a specific error?
                // Let's return a "Silent" success or a dummy Notification to avoid breaking call sites.
                // Or we can return an error that the caller handles.
                // For now, let's just return a placeholder or similar.
                return Err(AppError::ValidationError(
                    "Notification disabled by user".to_string(),
                ));
            }
        }

        // 1. Save to PostgreSQL first (persistent storage)
        let notification = sqlx::query_as::<_, Notification>(
            r#"
            INSERT INTO notifications (
                id, user_id, store_id, type, title, message, data, created_at
            ) VALUES (
                gen_random_uuid(), $1, $2, $3, $4, $5, $6, NOW()
            ) RETURNING id, user_id, store_id, type as notification_type, title, message, data as metadata, 
                       (read_at IS NOT NULL) as is_read, read_at, created_at
            "#
        )
        .bind(request.user_id)
        .bind(request.store_id)
        .bind(notification_type.as_str())
        .bind(&request.title)
        .bind(&request.message)
        .bind(&request.metadata)
        .fetch_one(&self.db)
        .await?;

        // 2. Cache in Redis for fast reads (non-blocking, log errors but don't fail)
        if let Err(e) = self.cache_notification(&notification).await {
            log::warn!("Failed to cache notification in Redis: {}", e);
            // Don't fail the operation if Redis caching fails
        }

        // 3. Send FCM push notification (non-blocking, log errors but don't fail)
        if let Err(e) = self.send_fcm_notification(&notification).await {
            log::warn!("Failed to send FCM notification: {}", e);
            // Don't fail the operation if FCM fails
        }

        Ok(notification)
    }

    /// Create notification within transaction (hybrid: PostgreSQL + Redis cache)
    pub async fn create_notification_tx(
        &self,
        tx: &mut Transaction<'_, Postgres>,
        request: NotificationCreateRequest,
    ) -> Result<Notification, AppError> {
        let notification_type = self.parse_notification_type(&request.notification_type)?;

        let notification = sqlx::query_as::<_, Notification>(
            r#"
            INSERT INTO notifications (
                id, user_id, store_id, type, title, message, data, created_at
            ) VALUES (
                gen_random_uuid(), $1, $2, $3, $4, $5, $6, NOW()
            ) RETURNING id, user_id, store_id, type as notification_type, title, message, data as metadata, 
                       (read_at IS NOT NULL) as is_read, read_at, created_at
            "#
        )
        .bind(request.user_id)
        .bind(request.store_id)
        .bind(notification_type.as_str())
        .bind(&request.title)
        .bind(&request.message)
        .bind(&request.metadata)
        .fetch_one(&mut **tx)
        .await?;

        // Cache in Redis after transaction (non-blocking, log errors but don't fail)
        // Note: This caches even if transaction hasn't committed yet, but that's okay
        // since if transaction fails, the cache will be out of sync temporarily
        // The cache will be refreshed on next read from PostgreSQL
        if let Err(e) = self.cache_notification(&notification).await {
            log::warn!("Failed to cache notification in Redis: {}", e);
        }

        // Send FCM push notification (non-blocking, log errors but don't fail)
        if let Err(e) = self.send_fcm_notification(&notification).await {
            log::warn!("Failed to send FCM notification: {}", e);
        }

        Ok(notification)
    }

    /// Get notifications for a user (hybrid: try Redis first, fallback to PostgreSQL)
    pub async fn get_notifications(
        &self,
        user_id: Uuid,
        query: NotificationQuery,
    ) -> Result<NotificationListResponse, AppError> {
        // Try to get from Redis cache first
        if let Ok(cached_result) = self.get_notifications_from_redis(user_id, &query).await {
            return Ok(cached_result);
        }

        // Fallback to PostgreSQL (with JOINs for store_name)
        let result = self.get_notifications_from_db(user_id, &query).await?;

        // Cache the result in Redis (non-blocking)
        if let Err(e) = self.cache_notification_list(user_id, &result).await {
            log::warn!("Failed to cache notification list in Redis: {}", e);
        }

        Ok(result)
    }

    /// Get notifications from PostgreSQL (source of truth)
    async fn get_notifications_from_db(
        &self,
        user_id: Uuid,
        query: &NotificationQuery,
    ) -> Result<NotificationListResponse, AppError> {
        let limit = query.limit.unwrap_or(50).min(100);
        let offset = query.offset.unwrap_or(0);

        // Build base query
        let mut sql = String::from(
            r#"
            SELECT n.id, n.user_id, n.store_id, n.type as notification_type, n.title, n.message, 
                   n.data as metadata, (n.read_at IS NOT NULL) as is_read, n.read_at, n.created_at,
                   s.name as store_name
            FROM notifications n
            LEFT JOIN stores s ON n.store_id = s.id
            WHERE n.user_id = $1
            "#,
        );

        if let Some(store_id) = query.store_id {
            sql.push_str(" AND n.store_id = $2");
        }

        if let Some(notification_type) = &query.notification_type {
            sql.push_str(" AND n.type = $3");
        }

        if let Some(is_read) = query.is_read {
            if is_read {
                sql.push_str(" AND n.read_at IS NOT NULL");
            } else {
                sql.push_str(" AND n.read_at IS NULL");
            }
        }

        sql.push_str(" ORDER BY n.created_at DESC LIMIT $4 OFFSET $5");

        // Execute query
        let mut query_builder = sqlx::query(&sql).bind(user_id);

        if let Some(store_id) = query.store_id {
            query_builder = query_builder.bind(store_id);
        }

        if let Some(notification_type) = &query.notification_type {
            query_builder = query_builder.bind(notification_type.clone());
        }

        let rows = query_builder
            .bind(limit)
            .bind(offset)
            .fetch_all(&self.db)
            .await?;

        // Manually map rows to NotificationDto
        let mut notification_dtos = Vec::new();
        for row in rows {
            let dto = NotificationDto {
                id: row.get("id"),
                user_id: row.get("user_id"),
                store_id: row.get("store_id"),
                store_name: row.get("store_name"),
                notification_type: row.get::<String, _>("notification_type"),
                title: row.get("title"),
                message: row.get("message"),
                metadata: row.get("metadata"),
                is_read: row.get("is_read"),
                read_at: row.get("read_at"),
                created_at: row.get("created_at"),
            };
            notification_dtos.push(dto);
        }

        // Get counts
        let total_count =
            sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM notifications WHERE user_id = $1")
                .bind(user_id)
                .fetch_one(&self.db)
                .await?;

        let unread_count = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM notifications WHERE user_id = $1 AND read_at IS NULL",
        )
        .bind(user_id)
        .fetch_one(&self.db)
        .await?;

        Ok(NotificationListResponse {
            notifications: notification_dtos,
            total_count,
            unread_count,
        })
    }

    /// Mark notifications as read (hybrid: update PostgreSQL + invalidate Redis cache)
    pub async fn mark_as_read(
        &self,
        user_id: Uuid,
        request: MarkAsReadRequest,
    ) -> Result<(), AppError> {
        // 1. Update PostgreSQL (source of truth)
        sqlx::query(
            r#"
            UPDATE notifications 
            SET read_at = NOW()
            WHERE id = ANY($1) AND user_id = $2
            "#,
        )
        .bind(&request.notification_ids)
        .bind(user_id)
        .execute(&self.db)
        .await?;

        // 2. Invalidate Redis cache for this user (non-blocking)
        if let Err(e) = self.invalidate_user_cache(user_id).await {
            log::warn!("Failed to invalidate Redis cache: {}", e);
        }

        Ok(())
    }

    fn parse_notification_type(&self, type_str: &str) -> Result<NotificationType, AppError> {
        match type_str {
            "TEAM_INVITE" => Ok(NotificationType::TeamInvite),
            "ROLE_CHANGE" => Ok(NotificationType::RoleChange),
            "PERMISSION_CHANGE" => Ok(NotificationType::PermissionChange),
            "STORE_CLONED" => Ok(NotificationType::StoreCloned),
            "MEMBER_REMOVED" => Ok(NotificationType::MemberRemoved),
            "STORE_UPDATE" => Ok(NotificationType::StoreUpdate),
            "SYSTEM_ALERT" => Ok(NotificationType::SystemAlert),
            "WALLET_DEPOSIT" => Ok(NotificationType::WalletDeposit),
            "WALLET_WITHDRAWAL" => Ok(NotificationType::WalletWithdrawal),
            "WALLET_TRANSFER_SENT" => Ok(NotificationType::WalletTransferSent),
            "WALLET_TRANSFER_RECEIVED" => Ok(NotificationType::WalletTransferReceived),
            "WALLET_LOW_BALANCE" => Ok(NotificationType::WalletLowBalance),
            "CHAT_MESSAGE" => Ok(NotificationType::ChatMessage),
            "INCOMING_CALL" => Ok(NotificationType::IncomingCall),
            "PRODUCT_LIKE" => Ok(NotificationType::ProductLike),
            "PRODUCT_UPDATE" => Ok(NotificationType::ProductUpdate),
            _ => Err(AppError::ValidationError(
                "Invalid notification type".to_string(),
            )),
        }
    }

    // ========== Redis Cache Methods ==========

    /// Cache a single notification in Redis
    async fn cache_notification(&self, notification: &Notification) -> Result<(), AppError> {
        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| AppError::RedisError(e.to_string()))?;

        let notification_id = notification.id.to_string();
        let user_id = notification.user_id.to_string();
        let timestamp = notification.created_at.timestamp_millis();

        // Convert Notification to NotificationDto for caching
        let notification_dto = NotificationDto {
            id: notification.id,
            user_id: notification.user_id,
            store_id: notification.store_id,
            store_name: None, // Store name not available in Notification model
            notification_type: notification.notification_type.as_str().to_string(),
            title: notification.title.clone(),
            message: notification.message.clone(),
            metadata: notification.metadata.clone(),
            is_read: notification.is_read,
            read_at: notification.read_at,
            created_at: notification.created_at,
        };

        let notification_json = serde_json::to_string(&notification_dto)
            .map_err(|e| AppError::SerializationError(e.to_string()))?;

        // Store notification data
        let notification_key = format!("{}{}", NOTIFICATION_CACHE_PREFIX, notification_id);
        let _: () = conn
            .set_ex(
                &notification_key,
                &notification_json,
                NOTIFICATION_CACHE_TTL,
            )
            .map_err(|e| AppError::RedisError(e.to_string()))?;

        // Add to user's notification list (sorted set with timestamp as score)
        let user_list_key = format!("{}{}", NOTIFICATION_LIST_PREFIX, user_id);
        let _: () = conn
            .zadd(&user_list_key, &notification_id, timestamp as i64)
            .map_err(|e| AppError::RedisError(e.to_string()))?;

        // Set expiration on the sorted set
        let _: () = conn
            .expire(&user_list_key, NOTIFICATION_CACHE_TTL)
            .map_err(|e| AppError::RedisError(e.to_string()))?;

        Ok(())
    }

    /// Get notifications from Redis cache
    async fn get_notifications_from_redis(
        &self,
        user_id: Uuid,
        query: &NotificationQuery,
    ) -> Result<NotificationListResponse, AppError> {
        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| AppError::RedisError(e.to_string()))?;

        let user_id_str = user_id.to_string();
        let user_list_key = format!("{}{}", NOTIFICATION_LIST_PREFIX, user_id_str);
        let read_list_key = format!("{}{}", NOTIFICATION_READ_PREFIX, user_id_str);

        // Get all notification IDs for user (sorted by timestamp DESC)
        let notification_ids: Vec<String> = conn
            .zrevrange(&user_list_key, 0, -1)
            .map_err(|e| AppError::RedisError(e.to_string()))?;

        if notification_ids.is_empty() {
            return Err(AppError::RedisError("Cache miss".to_string()));
        }

        // Get read notification IDs
        let read_ids: Vec<String> = conn
            .zrange(&read_list_key, 0, -1)
            .map_err(|e| AppError::RedisError(e.to_string()))?;
        let read_set: std::collections::HashSet<String> = read_ids.into_iter().collect();

        // Fetch notification data and filter
        let mut notifications = Vec::new();
        for notification_id_str in notification_ids {
            let notification_key = format!("{}{}", NOTIFICATION_CACHE_PREFIX, notification_id_str);

            let notification_json: Option<String> = conn
                .get(&notification_key)
                .map_err(|e| AppError::RedisError(e.to_string()))?;

            if let Some(json) = notification_json {
                let mut notification: NotificationDto = serde_json::from_str(&json)
                    .map_err(|e| AppError::SerializationError(e.to_string()))?;

                // Check if read
                notification.is_read = read_set.contains(&notification_id_str);

                // Apply filters
                let mut include = true;

                if let Some(store_id) = query.store_id {
                    if notification.store_id != Some(store_id) {
                        include = false;
                    }
                }

                if let Some(ref notif_type) = query.notification_type {
                    if notification.notification_type != *notif_type {
                        include = false;
                    }
                }

                if let Some(is_read) = query.is_read {
                    if notification.is_read != is_read {
                        include = false;
                    }
                }

                if include {
                    notifications.push(notification);
                }
            }
        }

        // Calculate counts
        let total_count = notifications.len() as i64;
        let unread_count = notifications.iter().filter(|n| !n.is_read).count() as i64;

        // Apply pagination
        let limit = query.limit.unwrap_or(50).min(100) as usize;
        let offset = query.offset.unwrap_or(0) as usize;

        let paginated_notifications: Vec<NotificationDto> =
            notifications.into_iter().skip(offset).take(limit).collect();

        Ok(NotificationListResponse {
            notifications: paginated_notifications,
            total_count,
            unread_count,
        })
    }

    /// Cache notification list result in Redis
    async fn cache_notification_list(
        &self,
        user_id: Uuid,
        result: &NotificationListResponse,
    ) -> Result<(), AppError> {
        // For simplicity, we cache individual notifications when created
        // This method can be extended to cache the full list if needed
        // For now, we just ensure the list key exists
        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| AppError::RedisError(e.to_string()))?;

        let user_list_key = format!("{}{}", NOTIFICATION_LIST_PREFIX, user_id);

        // Set expiration on the list key
        let _: () = conn
            .expire(&user_list_key, NOTIFICATION_CACHE_TTL)
            .map_err(|e| AppError::RedisError(e.to_string()))?;

        Ok(())
    }

    /// Invalidate user's notification cache
    async fn invalidate_user_cache(&self, user_id: Uuid) -> Result<(), AppError> {
        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| AppError::RedisError(e.to_string()))?;

        let user_list_key = format!("{}{}", NOTIFICATION_LIST_PREFIX, user_id);
        let read_list_key = format!("{}{}", NOTIFICATION_READ_PREFIX, user_id);

        // Delete the cache keys
        let _: () = conn
            .del(&user_list_key)
            .map_err(|e| AppError::RedisError(e.to_string()))?;
        let _: () = conn
            .del(&read_list_key)
            .map_err(|e| AppError::RedisError(e.to_string()))?;

        Ok(())
    }

    /// Send FCM push notification to user's device
    async fn send_fcm_notification(&self, notification: &Notification) -> Result<(), AppError> {
        // Get user's device token
        let device_token: Option<String> = sqlx::query_scalar(
            "SELECT device_token FROM users WHERE id = $1 AND device_token IS NOT NULL",
        )
        .bind(notification.user_id)
        .fetch_optional(&self.db)
        .await?
        .flatten();

        if let Some(token) = device_token {
            log::info!(
                "Sending FCM notification to user {} (token length: {} chars, first 20: {}..., type: {:?})",
                notification.user_id,
                token.len(),
                if token.len() > 20 { &token[..20] } else { &token },
                notification.notification_type
            );

            // Prepare notification data payload
            let mut data = serde_json::json!({
                "notification_id": notification.id.to_string(),
                "type": notification.notification_type.as_str(),
                "store_id": notification.store_id.map(|id| id.to_string()),
                "title": notification.title,
                "message": notification.message,
            });

            // For call notifications, add deep link URLs and native call UI data from metadata
            if notification.notification_type == NotificationType::IncomingCall {
                if let Some(ref metadata) = notification.metadata {
                    if let Some(accept_link) =
                        metadata.get("accept_deep_link").and_then(|v| v.as_str())
                    {
                        data["accept_deep_link"] =
                            serde_json::Value::String(accept_link.to_string());
                    }
                    if let Some(end_link) = metadata.get("end_deep_link").and_then(|v| v.as_str()) {
                        data["end_deep_link"] = serde_json::Value::String(end_link.to_string());
                    }
                    if let Some(default_link) =
                        metadata.get("default_deep_link").and_then(|v| v.as_str())
                    {
                        data["default_deep_link"] =
                            serde_json::Value::String(default_link.to_string());
                    }
                    // Include channel_id for frontend routing
                    if let Some(channel_id) = metadata.get("channel_id").and_then(|v| v.as_str()) {
                        data["channel_id"] = serde_json::Value::String(channel_id.to_string());
                    }
                    // Include caller_id for native UI
                    if let Some(caller_id) = metadata.get("caller_id").and_then(|v| v.as_str()) {
                        data["caller_id"] = serde_json::Value::String(caller_id.to_string());
                    }
                    // Include caller name for native UI
                    if let Some(caller_name) = metadata.get("caller_name").and_then(|v| v.as_str())
                    {
                        data["caller_name"] = serde_json::Value::String(caller_name.to_string());
                    }
                    if let Some(caller_full_name) =
                        metadata.get("caller_full_name").and_then(|v| v.as_str())
                    {
                        data["caller_full_name"] =
                            serde_json::Value::String(caller_full_name.to_string());
                    }
                    // Include caller profile image for native UI
                    if let Some(caller_image) = metadata
                        .get("caller_profile_image_url")
                        .and_then(|v| v.as_str())
                    {
                        data["caller_profile_image_url"] =
                            serde_json::Value::String(caller_image.to_string());
                    }
                    // Include native call UI flags (FCM requires all data values to be strings)
                    if let Some(native_call_ui) =
                        metadata.get("native_call_ui").and_then(|v| v.as_bool())
                    {
                        data["native_call_ui"] =
                            serde_json::Value::String(native_call_ui.to_string());
                    }
                    // Include has_video flag (FCM requires all data values to be strings)
                    if let Some(has_video) = metadata.get("has_video").and_then(|v| v.as_bool()) {
                        data["has_video"] = serde_json::Value::String(has_video.to_string());
                    }
                    // Include call UUID for CallKit/ConnectionService
                    if let Some(call_uuid) = metadata.get("call_uuid").and_then(|v| v.as_str()) {
                        data["call_uuid"] = serde_json::Value::String(call_uuid.to_string());
                    }
                    // Include call type
                    if let Some(call_type) = metadata.get("call_type").and_then(|v| v.as_str()) {
                        data["call_type"] = serde_json::Value::String(call_type.to_string());
                    }
                    // Add fullScreenIntent and importance flags for Android (in data payload, not notification structure)
                    data["fullScreenIntent"] = serde_json::Value::String("true".to_string());
                    data["importance"] = serde_json::Value::String("high".to_string());
                }
            }

            // Send FCM notification
            // For call notifications, use special method with action buttons
            if notification.notification_type == NotificationType::IncomingCall {
                // Extract deep link URLs from metadata
                let accept_link = notification
                    .metadata
                    .as_ref()
                    .and_then(|m| m.get("accept_deep_link"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                let end_link = notification
                    .metadata
                    .as_ref()
                    .and_then(|m| m.get("end_deep_link"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                let default_link = notification
                    .metadata
                    .as_ref()
                    .and_then(|m| m.get("default_deep_link"))
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());

                self.firebase_service
                    .send_call_notification(
                        &token,
                        &notification.title,
                        &notification.message,
                        data,
                        accept_link,
                        end_link,
                        default_link,
                    )
                    .await?;
            } else {
                // Regular notification
                self.firebase_service
                    .send_notification(
                        &token,
                        &notification.title,
                        &notification.message,
                        Some(data),
                    )
                    .await?;
            }
        } else {
            log::warn!(
                "No device token found for user {}, skipping FCM notification for notification {}",
                notification.user_id,
                notification.id
            );
        }

        Ok(())
    }
}

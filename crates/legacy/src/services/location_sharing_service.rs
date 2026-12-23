use crate::errors::AppError;
use crate::models::location_sharing::{
    LocationSharingSession, LocationSharingSessionDto, LocationUpdateDto,
    StartLocationSharingRequest,
};
use chrono::{Duration, Utc};
use redis::Client as RedisClient;
use sqlx::{Pool, Postgres, Row};
use uuid::Uuid;

/// Service responsible for location sharing sessions and updates
/// Location updates are stored in Redis with TTL (not in database) for privacy
pub struct LocationSharingService {
    db: Pool<Postgres>,
    redis: RedisClient,
}

impl LocationSharingService {
    pub fn new(db: Pool<Postgres>, redis: RedisClient) -> Self {
        Self { db, redis }
    }

    /// Generate Redis key for location updates list
    fn location_updates_key(session_id: &Uuid) -> String {
        format!("location:session:{}:updates", session_id)
    }

    /// Start a location sharing session
    pub async fn start_sharing(
        &self,
        sharer_id: Uuid,
        req: &StartLocationSharingRequest,
    ) -> Result<LocationSharingSessionDto, AppError> {
        // Validate sharer and recipient are different
        if sharer_id == req.recipient_id {
            return Err(AppError::BadRequestError(
                "Cannot share location with yourself".to_string(),
            ));
        }

        // Validate recipient exists
        let recipient_exists =
            sqlx::query_scalar::<_, bool>("SELECT EXISTS(SELECT 1 FROM users WHERE id = $1)")
                .bind(req.recipient_id)
                .fetch_one(&self.db)
                .await?;

        if !recipient_exists {
            return Err(AppError::BadRequestError("Recipient not found".to_string()));
        }

        // If conversation_id provided, validate user is participant
        if let Some(conv_id) = req.conversation_id {
            let is_participant = sqlx::query_scalar::<_, bool>(
                r#"
                SELECT EXISTS(
                    SELECT 1 FROM conversations
                    WHERE id = $1
                      AND (participant1_id = $2 OR participant2_id = $2 OR team_participant_id = $2)
                )
                "#,
            )
            .bind(conv_id)
            .bind(sharer_id)
            .fetch_one(&self.db)
            .await?;

            if !is_participant {
                return Err(AppError::BadRequestError(
                    "You are not a participant in this conversation".to_string(),
                ));
            }
        }

        // Calculate expiration time if duration provided
        let expires_at = req
            .duration_minutes
            .map(|minutes| Utc::now() + Duration::minutes(minutes as i64));

        // Create session
        let session = sqlx::query_as::<_, LocationSharingSession>(
            r#"
            INSERT INTO location_sharing_sessions (
                conversation_id,
                sharer_id,
                recipient_id,
                status,
                expires_at
            )
            VALUES ($1, $2, $3, 'active', $4)
            RETURNING *
            "#,
        )
        .bind(req.conversation_id)
        .bind(sharer_id)
        .bind(req.recipient_id)
        .bind(expires_at)
        .fetch_one(&self.db)
        .await?;

        // Build DTO with participant info
        let mut dto = LocationSharingSessionDto::from(session.clone());

        // Fetch sharer info
        if let Ok(row) = sqlx::query(
            r#"
            SELECT first_name, last_name
            FROM users
            WHERE id = $1
            "#,
        )
        .bind(sharer_id)
        .fetch_one(&self.db)
        .await
        {
            let first_name: Option<String> = row.try_get("first_name").unwrap_or(None);
            let last_name: Option<String> = row.try_get("last_name").unwrap_or(None);

            let full_name = match (&first_name, &last_name) {
                (Some(f), Some(l)) => Some(format!("{} {}", f, l)),
                (Some(f), None) => Some(f.clone()),
                (None, Some(l)) => Some(l.clone()),
                (None, None) => None,
            };

            dto.sharer_name = first_name.or_else(|| last_name.clone());
            dto.sharer_full_name = full_name;
        }

        // Fetch recipient info
        if let Ok(row) = sqlx::query(
            r#"
            SELECT first_name, last_name
            FROM users
            WHERE id = $1
            "#,
        )
        .bind(req.recipient_id)
        .fetch_one(&self.db)
        .await
        {
            let first_name: Option<String> = row.try_get("first_name").unwrap_or(None);
            let last_name: Option<String> = row.try_get("last_name").unwrap_or(None);

            let full_name = match (&first_name, &last_name) {
                (Some(f), Some(l)) => Some(format!("{} {}", f, l)),
                (Some(f), None) => Some(f.clone()),
                (None, Some(l)) => Some(l.clone()),
                (None, None) => None,
            };

            dto.recipient_name = first_name.or_else(|| last_name.clone());
            dto.recipient_full_name = full_name;
        }

        Ok(dto)
    }

    /// Stop a location sharing session
    pub async fn stop_sharing(&self, session_id: Uuid, user_id: Uuid) -> Result<(), AppError> {
        // Get session and validate ownership
        let session = sqlx::query_as::<_, LocationSharingSession>(
            r#"
            SELECT * FROM location_sharing_sessions
            WHERE id = $1 AND sharer_id = $2
            "#,
        )
        .bind(session_id)
        .bind(user_id)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| {
            AppError::BadRequestError("Session not found or you don't have permission".to_string())
        })?;

        // Check if already ended
        if session.status == "ended" {
            return Err(AppError::BadRequestError(
                "Session is already ended".to_string(),
            ));
        }

        // Update session
        sqlx::query(
            r#"
            UPDATE location_sharing_sessions
            SET status = 'ended',
                ended_at = NOW(),
                updated_at = NOW()
            WHERE id = $1
            "#,
        )
        .bind(session_id)
        .execute(&self.db)
        .await?;

        // Delete location updates from Redis (privacy: no persistent storage)
        let mut conn =
            self.redis.get_async_connection().await.map_err(|e| {
                AppError::RedisError(format!("Failed to get Redis connection: {}", e))
            })?;

        let key = Self::location_updates_key(&session_id);
        let _: () = redis::cmd("DEL")
            .arg(&key)
            .query_async(&mut conn)
            .await
            .map_err(|e| {
                AppError::RedisError(format!("Failed to delete location updates: {}", e))
            })?;

        Ok(())
    }

    /// Pause a location sharing session
    pub async fn pause_sharing(&self, session_id: Uuid, user_id: Uuid) -> Result<(), AppError> {
        // Get session and validate ownership
        let session = sqlx::query_as::<_, LocationSharingSession>(
            r#"
            SELECT * FROM location_sharing_sessions
            WHERE id = $1 AND sharer_id = $2
            "#,
        )
        .bind(session_id)
        .bind(user_id)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| {
            AppError::BadRequestError("Session not found or you don't have permission".to_string())
        })?;

        if session.status != "active" {
            return Err(AppError::BadRequestError(
                "Only active sessions can be paused".to_string(),
            ));
        }

        // Update session
        sqlx::query(
            r#"
            UPDATE location_sharing_sessions
            SET status = 'paused',
                updated_at = NOW()
            WHERE id = $1
            "#,
        )
        .bind(session_id)
        .execute(&self.db)
        .await?;

        Ok(())
    }

    /// Resume a paused location sharing session
    pub async fn resume_sharing(&self, session_id: Uuid, user_id: Uuid) -> Result<(), AppError> {
        // Get session and validate ownership
        let session = sqlx::query_as::<_, LocationSharingSession>(
            r#"
            SELECT * FROM location_sharing_sessions
            WHERE id = $1 AND sharer_id = $2
            "#,
        )
        .bind(session_id)
        .bind(user_id)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| {
            AppError::BadRequestError("Session not found or you don't have permission".to_string())
        })?;

        if session.status != "paused" {
            return Err(AppError::BadRequestError(
                "Only paused sessions can be resumed".to_string(),
            ));
        }

        // Check if expired
        if let Some(expires_at) = session.expires_at {
            if Utc::now() > expires_at {
                return Err(AppError::BadRequestError("Session has expired".to_string()));
            }
        }

        // Update session
        sqlx::query(
            r#"
            UPDATE location_sharing_sessions
            SET status = 'active',
                updated_at = NOW()
            WHERE id = $1
            "#,
        )
        .bind(session_id)
        .execute(&self.db)
        .await?;

        Ok(())
    }

    /// Get active sessions for a user (as sharer or recipient)
    pub async fn get_active_sessions_for_user(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<LocationSharingSessionDto>, AppError> {
        let sessions = sqlx::query_as::<_, LocationSharingSession>(
            r#"
            SELECT * FROM location_sharing_sessions
            WHERE (sharer_id = $1 OR recipient_id = $1)
              AND status = 'active'
              AND (expires_at IS NULL OR expires_at > NOW())
            ORDER BY started_at DESC
            "#,
        )
        .bind(user_id)
        .fetch_all(&self.db)
        .await?;

        let mut dtos = Vec::new();

        for session in sessions {
            let mut dto = LocationSharingSessionDto::from(session.clone());

            // Fetch sharer info
            if let Ok(row) = sqlx::query(
                r#"
                SELECT first_name, last_name
                FROM users
                WHERE id = $1
                "#,
            )
            .bind(session.sharer_id)
            .fetch_one(&self.db)
            .await
            {
                let first_name: Option<String> = row.try_get("first_name").unwrap_or(None);
                let last_name: Option<String> = row.try_get("last_name").unwrap_or(None);

                let full_name = match (&first_name, &last_name) {
                    (Some(f), Some(l)) => Some(format!("{} {}", f, l)),
                    (Some(f), None) => Some(f.clone()),
                    (None, Some(l)) => Some(l.clone()),
                    (None, None) => None,
                };

                dto.sharer_name = first_name.or_else(|| last_name.clone());
                dto.sharer_full_name = full_name;
            }

            // Fetch recipient info
            if let Ok(row) = sqlx::query(
                r#"
                SELECT first_name, last_name
                FROM users
                WHERE id = $1
                "#,
            )
            .bind(session.recipient_id)
            .fetch_one(&self.db)
            .await
            {
                let first_name: Option<String> = row.try_get("first_name").unwrap_or(None);
                let last_name: Option<String> = row.try_get("last_name").unwrap_or(None);

                let full_name = match (&first_name, &last_name) {
                    (Some(f), Some(l)) => Some(format!("{} {}", f, l)),
                    (Some(f), None) => Some(f.clone()),
                    (None, Some(l)) => Some(l.clone()),
                    (None, None) => None,
                };

                dto.recipient_name = first_name.or_else(|| last_name.clone());
                dto.recipient_full_name = full_name;
            }

            dtos.push(dto);
        }

        Ok(dtos)
    }

    /// Store a location update in Redis (not database for privacy)
    pub async fn store_location_update(
        &self,
        session_id: Uuid,
        sharer_id: Uuid,
        latitude: f64,
        longitude: f64,
        accuracy: Option<f64>,
        heading: Option<f64>,
        speed: Option<f64>,
    ) -> Result<LocationUpdateDto, AppError> {
        // Validate coordinates
        if !(-90.0..=90.0).contains(&latitude) {
            return Err(AppError::BadRequestError(
                "Invalid latitude (must be between -90 and 90)".to_string(),
            ));
        }
        if !(-180.0..=180.0).contains(&longitude) {
            return Err(AppError::BadRequestError(
                "Invalid longitude (must be between -180 and 180)".to_string(),
            ));
        }

        // Validate session exists, is active, and user is sharer
        let session = sqlx::query_as::<_, LocationSharingSession>(
            r#"
            SELECT * FROM location_sharing_sessions
            WHERE id = $1 AND sharer_id = $2 AND status = 'active'
            "#,
        )
        .bind(session_id)
        .bind(sharer_id)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| {
            AppError::BadRequestError(
                "Session not found, not active, or you don't have permission".to_string(),
            )
        })?;

        // Check if expired
        if let Some(expires_at) = session.expires_at {
            if Utc::now() > expires_at {
                return Err(AppError::BadRequestError("Session has expired".to_string()));
            }
        }

        // Calculate TTL based on session expiration
        let ttl_secs = if let Some(expires_at) = session.expires_at {
            let remaining = expires_at.signed_duration_since(Utc::now());
            remaining.num_seconds().max(0) as usize
        } else {
            // Default TTL of 24 hours if no expiration set
            86400
        };

        // Create location update DTO
        let timestamp = Utc::now();
        let update_dto = LocationUpdateDto {
            id: Uuid::new_v4(),
            session_id,
            latitude,
            longitude,
            accuracy,
            heading,
            speed,
            timestamp,
        };

        // Store in Redis sorted set (timestamp as score for ordering)
        let mut conn =
            self.redis.get_async_connection().await.map_err(|e| {
                AppError::RedisError(format!("Failed to get Redis connection: {}", e))
            })?;

        let key = Self::location_updates_key(&session_id);
        let update_json = serde_json::to_string(&update_dto)
            .map_err(|e| AppError::SerializationError(e.to_string()))?;

        // Add to sorted set with timestamp as score
        let timestamp_score = timestamp.timestamp_millis() as f64;
        let _: () = redis::cmd("ZADD")
            .arg(&key)
            .arg(timestamp_score)
            .arg(&update_json)
            .query_async(&mut conn)
            .await
            .map_err(|e| AppError::RedisError(format!("Failed to store location update: {}", e)))?;

        // Set TTL on the sorted set (expires when session expires)
        let _: () = redis::cmd("EXPIRE")
            .arg(&key)
            .arg(ttl_secs)
            .query_async(&mut conn)
            .await
            .map_err(|e| AppError::RedisError(format!("Failed to set TTL: {}", e)))?;

        Ok(update_dto)
    }

    /// Get location history for a session from Redis
    pub async fn get_location_history(
        &self,
        session_id: Uuid,
        user_id: Uuid,
    ) -> Result<Vec<LocationUpdateDto>, AppError> {
        // Validate user has access (sharer or recipient)
        let _session = sqlx::query_as::<_, LocationSharingSession>(
            r#"
            SELECT * FROM location_sharing_sessions
            WHERE id = $1 AND (sharer_id = $2 OR recipient_id = $2)
            "#,
        )
        .bind(session_id)
        .bind(user_id)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| {
            AppError::BadRequestError("Session not found or you don't have access".to_string())
        })?;

        // Get location updates from Redis sorted set
        let mut conn =
            self.redis.get_async_connection().await.map_err(|e| {
                AppError::RedisError(format!("Failed to get Redis connection: {}", e))
            })?;

        let key = Self::location_updates_key(&session_id);

        // Get all updates from sorted set (ordered by timestamp)
        let updates_json: Vec<String> = redis::cmd("ZRANGE")
            .arg(&key)
            .arg(0)
            .arg(-1)
            .query_async(&mut conn)
            .await
            .map_err(|e| AppError::RedisError(format!("Failed to get location history: {}", e)))?;

        let mut updates = Vec::new();
        for json_str in updates_json {
            match serde_json::from_str::<LocationUpdateDto>(&json_str) {
                Ok(update) => updates.push(update),
                Err(e) => {
                    // Log error but continue with other updates
                    log::warn!("Failed to deserialize location update: {}", e);
                }
            }
        }

        Ok(updates)
    }

    /// Get session by ID (for validation)
    pub async fn get_session(&self, session_id: Uuid) -> Result<LocationSharingSession, AppError> {
        let session = sqlx::query_as::<_, LocationSharingSession>(
            r#"
            SELECT * FROM location_sharing_sessions
            WHERE id = $1
            "#,
        )
        .bind(session_id)
        .fetch_optional(&self.db)
        .await?
        .ok_or_else(|| {
            AppError::BadRequestError("Location sharing session not found".to_string())
        })?;

        Ok(session)
    }
}

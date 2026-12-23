use crate::{
    config::Config,
    errors::AppError,
    models::call::{
        call::{CallFrequencyType, CallIntentType, CallLocationType, CallUrgencyLevel},
        call_queue::{CallQueue, CallQueueDto, QueuePositionResponse},
    },
};
use chrono::{Duration, Utc};
use log::{error, info};
use sqlx::{Pool, Postgres, Row};
use uuid::Uuid;

#[derive(Clone)]
pub struct CallQueueService {
    db: Pool<Postgres>,
    config: Config,
}

impl CallQueueService {
    pub fn new(db: Pool<Postgres>, config: Config) -> Self {
        Self { db, config }
    }

    /// Check if a user is currently on an active call
    pub async fn is_user_busy(&self, user_id: &str) -> Result<bool, AppError> {
        let busy = sqlx::query_scalar::<_, bool>(
            r#"
            SELECT EXISTS(
                SELECT 1 FROM calls 
                WHERE (caller_id = $1 OR callee_id = $1) 
                AND status IN ('ringing', 'accepted')
            )
            "#,
        )
        .bind(user_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| {
            error!("Database error checking if user is busy: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(busy)
    }

    /// Check if all target recipients (team members or owner) are busy
    pub async fn are_all_recipients_busy(
        &self,
        recipient_user_ids: &[String],
    ) -> Result<bool, AppError> {
        if recipient_user_ids.is_empty() {
            return Ok(false);
        }

        // Check if all recipients are busy
        let busy_count = sqlx::query_scalar::<_, i64>(
            r#"
            SELECT COUNT(DISTINCT user_id) 
            FROM (
                SELECT caller_id as user_id FROM calls 
                WHERE caller_id = ANY($1) AND status IN ('ringing', 'accepted')
                UNION
                SELECT callee_id as user_id FROM calls 
                WHERE callee_id = ANY($1) AND status IN ('ringing', 'accepted')
            ) busy_users
            "#,
        )
        .bind(recipient_user_ids)
        .fetch_one(&self.db)
        .await
        .map_err(|e| {
            error!("Database error checking if recipients are busy: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(busy_count == recipient_user_ids.len() as i64)
    }

    /// Add a call to the queue
    pub async fn add_to_queue(
        &self,
        store_id: Uuid,
        caller_id: &str,
        intent_type: Option<CallIntentType>,
        request_description: Option<&str>,
        urgency_level: Option<CallUrgencyLevel>,
        is_one_time: Option<bool>,
        location_type: Option<CallLocationType>,
        frequency_type: Option<CallFrequencyType>,
        queue_timeout_seconds: i32,
    ) -> Result<CallQueue, AppError> {
        // Get current queue size for this store
        let current_queue_size = sqlx::query_scalar::<_, i64>(
            r#"
            SELECT COUNT(*) FROM call_queue 
            WHERE store_id = $1 AND status = 'queued'
            "#,
        )
        .bind(store_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| {
            error!("Database error getting queue size: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        // Calculate queue position (1-based)
        let queue_position = (current_queue_size + 1) as i32;

        // Calculate expiration time
        let expires_at = Utc::now() + Duration::seconds(queue_timeout_seconds as i64);

        // Insert into queue
        let queue_entry = sqlx::query_as!(
            CallQueue,
            r#"
            INSERT INTO call_queue (
                store_id, caller_id, intent_type, request_description, urgency_level,
                is_one_time, location_type, frequency_type, queue_position, expires_at
            )
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
            RETURNING id, store_id, caller_id, callee_id, 
                      intent_type as "intent_type: _", request_description, 
                      urgency_level as "urgency_level: _", is_one_time, 
                      location_type as "location_type: _", frequency_type as "frequency_type: _",
                      queue_position, channel_id, status, created_at, expires_at, connected_at, updated_at
            "#,
            store_id,
            caller_id,
            intent_type as Option<CallIntentType>,
            request_description,
            urgency_level as Option<CallUrgencyLevel>,
            is_one_time,
            location_type as Option<CallLocationType>,
            frequency_type as Option<CallFrequencyType>,
            queue_position,
            expires_at
        )
        .fetch_one(&self.db)
        .await
        .map_err(|e| {
            error!("Database error adding to queue: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        info!(
            "Added call to queue: store_id={}, caller_id={}, position={}",
            store_id, caller_id, queue_position
        );

        Ok(queue_entry)
    }

    /// Get next call from queue for a store
    pub async fn get_next_queued_call(
        &self,
        store_id: Uuid,
    ) -> Result<Option<CallQueue>, AppError> {
        let queue_entry = sqlx::query_as!(
            CallQueue,
            r#"
            SELECT id, store_id, caller_id, callee_id, 
                   intent_type as "intent_type: _", request_description, 
                   urgency_level as "urgency_level: _", is_one_time, 
                   location_type as "location_type: _", frequency_type as "frequency_type: _",
                   queue_position, channel_id, status, created_at, expires_at, connected_at, updated_at
            FROM call_queue
            WHERE store_id = $1 
            AND status = 'queued'
            AND expires_at > NOW()
            ORDER BY queue_position ASC, created_at ASC
            LIMIT 1
            "#,
            store_id
        )
        .fetch_optional(&self.db)
        .await
        .map_err(|e| {
            error!("Database error getting next queued call: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(queue_entry)
    }

    /// Update queue entry when connecting to a team member
    pub async fn connect_queued_call(
        &self,
        queue_id: Uuid,
        callee_id: &str,
        channel_id: &str,
    ) -> Result<CallQueue, AppError> {
        let queue_entry = sqlx::query_as!(
            CallQueue,
            r#"
            UPDATE call_queue
            SET callee_id = $1, channel_id = $2, status = 'connecting', updated_at = NOW()
            WHERE id = $3 AND status = 'queued'
            RETURNING id, store_id, caller_id, callee_id, 
                      intent_type as "intent_type: _", request_description, 
                      urgency_level as "urgency_level: _", is_one_time, 
                      location_type as "location_type: _", frequency_type as "frequency_type: _",
                      queue_position, channel_id, status, created_at, expires_at, connected_at, updated_at
            "#,
            callee_id,
            channel_id,
            queue_id
        )
        .fetch_optional(&self.db)
        .await
        .map_err(|e| {
            error!("Database error connecting queued call: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        queue_entry.ok_or_else(|| {
            AppError::NotFoundError("Queue entry not found or already processed".to_string())
        })
    }

    /// Mark queued call as connected
    pub async fn mark_queued_call_connected(&self, queue_id: Uuid) -> Result<(), AppError> {
        sqlx::query!(
            r#"
            UPDATE call_queue
            SET status = 'connected', connected_at = NOW(), updated_at = NOW()
            WHERE id = $1
            "#,
            queue_id
        )
        .execute(&self.db)
        .await
        .map_err(|e| {
            error!("Database error marking queued call as connected: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(())
    }

    /// Cancel a queued call (when caller hangs up)
    pub async fn cancel_queued_call(
        &self,
        queue_id: Uuid,
        caller_id: &str,
    ) -> Result<(), AppError> {
        // Update status to cancelled
        let updated = sqlx::query!(
            r#"
            UPDATE call_queue
            SET status = 'cancelled', updated_at = NOW()
            WHERE id = $1 AND caller_id = $2 AND status = 'queued'
            "#,
            queue_id,
            caller_id
        )
        .execute(&self.db)
        .await
        .map_err(|e| {
            error!("Database error cancelling queued call: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        if updated.rows_affected() == 0 {
            return Err(AppError::NotFoundError(
                "Queue entry not found or already processed".to_string(),
            ));
        }

        // Recalculate positions for remaining queued calls
        self.recalculate_queue_positions(
            sqlx::query_scalar::<_, Uuid>("SELECT store_id FROM call_queue WHERE id = $1")
                .bind(queue_id)
                .fetch_one(&self.db)
                .await
                .map_err(|e| AppError::DatabaseError(e.to_string()))?,
        )
        .await?;

        Ok(())
    }

    /// Recalculate queue positions after a call is removed
    pub async fn recalculate_queue_positions(&self, store_id: Uuid) -> Result<(), AppError> {
        // Get all queued calls ordered by created_at
        let queue_entries: Vec<(Uuid, i32)> = sqlx::query(
            r#"
            SELECT id, queue_position
            FROM call_queue
            WHERE store_id = $1 AND status = 'queued'
            ORDER BY created_at ASC
            "#,
        )
        .bind(store_id)
        .map(|row: sqlx::postgres::PgRow| {
            let id: Uuid = row.get("id");
            let queue_position: i32 = row.get("queue_position");
            (id, queue_position)
        })
        .fetch_all(&self.db)
        .await
        .map_err(|e| {
            error!("Database error getting queue entries: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        // Update positions (1-based)
        for (idx, (entry_id, _)) in queue_entries.iter().enumerate() {
            let new_position = (idx + 1) as i32;
            sqlx::query!(
                r#"
                UPDATE call_queue
                SET queue_position = $1, updated_at = NOW()
                WHERE id = $2
                "#,
                new_position,
                entry_id
            )
            .execute(&self.db)
            .await
            .map_err(|e| {
                error!("Database error updating queue position: {}", e);
                AppError::DatabaseError(e.to_string())
            })?;
        }

        Ok(())
    }

    /// Get queue position for a caller
    pub async fn get_queue_position(
        &self,
        queue_id: Uuid,
    ) -> Result<Option<QueuePositionResponse>, AppError> {
        let result = sqlx::query!(
            r#"
            SELECT 
                queue_position,
                (SELECT COUNT(*) FROM call_queue WHERE store_id = q.store_id AND status = 'queued') as total_in_queue
            FROM call_queue q
            WHERE id = $1 AND status = 'queued'
            "#,
            queue_id
        )
        .fetch_optional(&self.db)
        .await
        .map_err(|e| {
            error!("Database error getting queue position: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        if let Some(row) = result {
            Ok(Some(QueuePositionResponse {
                position: row.queue_position,
                total_in_queue: row.total_in_queue.unwrap_or(0) as i32,
                estimated_wait_time: None, // Can be calculated based on average call duration
            }))
        } else {
            Ok(None)
        }
    }

    /// Get all queued calls for a store (for store owners to view)
    pub async fn get_store_queue(&self, store_id: Uuid) -> Result<Vec<CallQueueDto>, AppError> {
        let queue_entries = sqlx::query_as!(
            CallQueue,
            r#"
            SELECT id, store_id, caller_id, callee_id, 
                   intent_type as "intent_type: _", request_description, 
                   urgency_level as "urgency_level: _", is_one_time, 
                   location_type as "location_type: _", frequency_type as "frequency_type: _",
                   queue_position, channel_id, status, created_at, expires_at, connected_at, updated_at
            FROM call_queue
            WHERE store_id = $1 AND status = 'queued'
            ORDER BY queue_position ASC, created_at ASC
            "#,
            store_id
        )
        .fetch_all(&self.db)
        .await
        .map_err(|e| {
            error!("Database error getting store queue: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(queue_entries.into_iter().map(|e| e.into()).collect())
    }

    /// Clean up expired queue entries
    pub async fn cleanup_expired_entries(&self) -> Result<usize, AppError> {
        let expired = sqlx::query!(
            r#"
            UPDATE call_queue
            SET status = 'expired', updated_at = NOW()
            WHERE status = 'queued' AND expires_at <= NOW()
            RETURNING id
            "#,
        )
        .fetch_all(&self.db)
        .await
        .map_err(|e| {
            error!("Database error cleaning up expired entries: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        let count = expired.len();

        // Recalculate positions for affected stores
        let store_ids: Vec<Uuid> = sqlx::query_scalar(
            r#"
            SELECT DISTINCT store_id FROM call_queue WHERE status = 'expired'
            "#,
        )
        .fetch_all(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        for store_id in store_ids {
            let _ = self.recalculate_queue_positions(store_id).await;
        }

        info!("Cleaned up {} expired queue entries", count);
        Ok(count)
    }
}

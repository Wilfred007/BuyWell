use chrono::{DateTime, Utc};
use redis::Client as RedisClient;
use serde::{Deserialize, Serialize};
use sqlx::PgPool;
use std::collections::HashMap;
use std::sync::Arc;
use uuid::Uuid;

use crate::errors::AppError;
use crate::handlers::batch_candidates_handler::CandidateInfo;
use crate::handlers::ws_handler::{UserConnMap, WsOutgoingMessage, SendText};

const BATCH_CALL_TIMEOUT_SECONDS: u64 = 30;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum CandidateStatus {
    Pending,
    Ringing { started_at: DateTime<Utc> },
    Reviewing { started_at: DateTime<Utc> },
    Declined { reason: String },
    TimedOut,
    Accepted,
    Unavailable,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchCallState {
    pub channel_id: String,
    pub batch_call_id: String,
    pub caller_id: String,
    pub candidate_queue: Vec<CandidateInfo>,
    pub current_candidate_index: usize,
    pub current_candidate_id: Option<String>,
    pub candidate_statuses: HashMap<String, CandidateStatus>,
    pub started_at: DateTime<Utc>,
    pub call_type: String,
    pub intent_type: String,
    pub request_description: String,
}

pub struct BatchDispatchService {
    pool: PgPool,
    redis: Arc<RedisClient>,
}

impl BatchCallState {
    pub fn new(
        channel_id: String,
        caller_id: String,
        candidates: Vec<CandidateInfo>,
        call_type: String,
        intent_type: String,
        request_description: String,
    ) -> Self {
        let batch_call_id = Uuid::new_v4().to_string();
        let mut candidate_statuses = HashMap::new();
        
        // Initialize all candidates as pending
        for candidate in &candidates {
            candidate_statuses.insert(candidate.id.clone(), CandidateStatus::Pending);
        }

        Self {
            channel_id,
            batch_call_id,
            caller_id,
            candidate_queue: candidates,
            current_candidate_index: 0,
            current_candidate_id: None,
            candidate_statuses,
            started_at: Utc::now(),
            call_type,
            intent_type,
            request_description,
        }
    }

    pub fn current_candidate(&self) -> Option<&CandidateInfo> {
        if self.current_candidate_index < self.candidate_queue.len() {
            Some(&self.candidate_queue[self.current_candidate_index])
        } else {
            None
        }
    }

    pub fn advance_to_next(&mut self) -> Option<&CandidateInfo> {
        self.current_candidate_index += 1;
        self.current_candidate()
    }

    pub fn has_more_candidates(&self) -> bool {
        self.current_candidate_index < self.candidate_queue.len()
    }

    pub fn update_status(&mut self, candidate_id: &str, status: CandidateStatus) {
        self.candidate_statuses.insert(candidate_id.to_string(), status);
    }
}

impl BatchDispatchService {
    pub fn new(pool: PgPool, redis: Arc<RedisClient>) -> Self {
        Self { pool, redis }
    }

    /// Initialize batch call state and store in Redis
    pub async fn init_batch_call(
        &self,
        channel_id: String,
        caller_id: String,
        candidates: Vec<CandidateInfo>,
        call_type: String,
        intent_type: String,
        request_description: String,
    ) -> Result<BatchCallState, AppError> {
        let state = BatchCallState::new(
            channel_id.clone(),
            caller_id,
            candidates,
            call_type,
            intent_type,
            request_description,
        );

        // Store in Redis with 5-minute TTL
        self.save_state(&state).await?;

        // Create dispatch log entries for all candidates
        for candidate in &state.candidate_queue {
            sqlx::query!(
                r#"
                INSERT INTO call_dispatch_log 
                (channel_id, batch_call_id, candidate_id, candidate_store_id, status)
                VALUES ($1, $2, $3, $4, 'pending')
                "#,
                state.channel_id,
                state.batch_call_id,
                Uuid::parse_str(&candidate.id).ok(),
                Uuid::parse_str(&candidate.store_id).ok(),
            )
            .execute(&self.pool)
            .await?;
        }

        Ok(state)
    }

    /// Get batch call state from Redis
    pub async fn get_state(&self, channel_id: &str) -> Result<Option<BatchCallState>, AppError> {
        let mut conn = self.redis.get_connection()
            .map_err(|e| AppError::RedisError(format!("Redis connection failed: {}", e)))?;

        let key = format!("batch_call:{}", channel_id);
        let state_json: Option<String> = redis::cmd("GET")
            .arg(&key)
            .query(&mut conn)
            .map_err(|e| AppError::RedisError(format!("Redis GET failed: {}", e)))?;

        if let Some(json) = state_json {
            let state: BatchCallState = serde_json::from_str(&json)
                .map_err(|e| AppError::SerializationError(format!("Failed to parse state: {}", e)))?;
            Ok(Some(state))
        } else {
            Ok(None)
        }
    }

    /// Save batch call state to Redis
    pub async fn save_state(&self, state: &BatchCallState) -> Result<(), AppError> {
        let mut conn = self.redis.get_connection()
            .map_err(|e| AppError::RedisError(format!("Redis connection failed: {}", e)))?;

        let key = format!("batch_call:{}", state.channel_id);
        let state_json = serde_json::to_string(state)
            .map_err(|e| AppError::SerializationError(format!("Failed to serialize state: {}", e)))?;

        redis::cmd("SETEX")
            .arg(&key)
            .arg(300) // 5 minutes TTL
            .arg(&state_json)
            .query(&mut conn)
            .map_err(|e| AppError::RedisError(format!("Redis SETEX failed: {}", e)))?;

        Ok(())
    }

    /// Update dispatch log status
    pub async fn update_dispatch_log(
        &self,
        channel_id: &str,
        candidate_id: &str,
        status: &str,
        reason: Option<&str>,
    ) -> Result<(), AppError> {
        let candidate_uuid = Uuid::parse_str(candidate_id)
            .map_err(|_| AppError::ValidationError("Invalid candidate ID".to_string()))?;

        sqlx::query!(
            r#"
            UPDATE call_dispatch_log
            SET status = $1,
                reason = $2,
                started_at = COALESCE(started_at, NOW()),
                ended_at = CASE WHEN $1 IN ('accepted', 'declined', 'timed_out', 'unavailable', 'cancelled') 
                           THEN NOW() ELSE ended_at END
            WHERE channel_id = $3 AND candidate_id = $4
            "#,
            status,
            reason,
            channel_id,
            candidate_uuid,
        )
        .execute(&self.pool)
        .await?;

        Ok(())
    }

    /// Broadcast candidate update to caller
    pub async fn broadcast_candidate_update(
        &self,
        user_conn_map: &UserConnMap,
        state: &BatchCallState,
        candidate_id: &str,
        status: &str,
        reason: Option<String>,
    ) {
        if let Some(sessions) = user_conn_map.get(&state.caller_id) {
            // Build candidate status list
            let candidates_status: Vec<serde_json::Value> = state
                .candidate_queue
                .iter()
                .map(|c| {
                    let status_str = match state.candidate_statuses.get(&c.id) {
                        Some(CandidateStatus::Pending) => "pending",
                        Some(CandidateStatus::Ringing { .. }) => "ringing",
                        Some(CandidateStatus::Reviewing { .. }) => "reviewing",
                        Some(CandidateStatus::Accepted) => "accepted",
                        Some(CandidateStatus::Declined { .. }) => "declined",
                        Some(CandidateStatus::TimedOut) => "timed_out",
                        Some(CandidateStatus::Unavailable) => "unavailable",
                        Some(CandidateStatus::Cancelled) => "cancelled",
                        None => "pending",
                    };

                    serde_json::json!({
                        "id": c.id,
                        "name": c.name,
                        "image_url": c.image_url,
                        "status": status_str,
                    })
                })
                .collect();

            let msg = WsOutgoingMessage::BatchCallCandidateUpdated {
                channel_id: state.channel_id.clone(),
                candidate_id: candidate_id.to_string(),
                status: status.to_string(),
                reason,
                candidates: candidates_status,
            };

            if let Ok(json) = serde_json::to_string(&msg) {
                for session in sessions.value().iter() {
                    session.do_send(SendText(json.clone()));
                }
            }
        }
    }

    /// Send terminal failure message to caller
    pub async fn send_dispatch_failed(
        &self,
        user_conn_map: &UserConnMap,
        caller_id: &str,
        channel_id: &str,
        reason: &str,
    ) {
        if let Some(sessions) = user_conn_map.get(caller_id) {
            let msg = WsOutgoingMessage::CallDispatchFailed {
                channel_id: channel_id.to_string(),
                reason: reason.to_string(),
            };

            if let Ok(json) = serde_json::to_string(&msg) {
                for session in sessions.value().iter() {
                    session.do_send(SendText(json.clone()));
                }
            }
        }
    }

    /// Delete batch call state from Redis
    pub async fn delete_state(&self, channel_id: &str) -> Result<(), AppError> {
        let mut conn = self.redis.get_connection()
            .map_err(|e| AppError::RedisError(format!("Redis connection failed: {}", e)))?;

        let key = format!("batch_call:{}", channel_id);
        redis::cmd("DEL")
            .arg(&key)
            .query(&mut conn)
            .map_err(|e| AppError::RedisError(format!("Redis DEL failed: {}", e)))?;

        Ok(())
    }
}

use crate::errors::AppError;
use crate::models::call::{
    call::Call, CallParticipant, CallParticipantRedis, CallSession, CallSessionWithDetails,
    CreateCallSession,
};
use chrono::Utc;
use nanoid::nanoid;
use redis::{Client as RedisClient, Commands};
use sqlx::postgres::PgPool;
use std::sync::Arc;
use uuid::Uuid;

const CALL_ID_ALPHABET: [char; 36] = [
    '1', '2', '3', '4', '5', '6', '7', '8', '9', '0', 'a', 'b', 'c', 'd', 'e', 'f', 'g', 'h', 'i',
    'j', 'k', 'l', 'm', 'n', 'o', 'p', 'q', 'r', 's', 't', 'u', 'v', 'w', 'x', 'y', 'z',
];

pub struct CallService {
    pool: Arc<PgPool>,
    redis: Arc<RedisClient>,
}

impl CallService {
    pub fn new(pool: Arc<PgPool>, redis: Arc<RedisClient>) -> Self {
        Self { pool, redis }
    }

    // Generate a unique call ID
    pub fn generate_call_id(&self) -> String {
        // Format: "kudi-xxxx-xxxx-xxxx" where x is alphanumeric
        format!(
            "kudi-{}-{}-{}",
            nanoid!(4, &CALL_ID_ALPHABET),
            nanoid!(4, &CALL_ID_ALPHABET),
            nanoid!(4, &CALL_ID_ALPHABET)
        )
    }

    // Create a new call session
    pub async fn create_call_session(
        &self,
        create_call: CreateCallSession,
        created_by: Uuid,
    ) -> Result<CallSession, AppError> {
        // Generate a call ID if not provided
        let call_id = match create_call.call_id {
            Some(id) => id,
            None => self.generate_call_id(),
        };

        let call_session = sqlx::query_as!(
            CallSession,
            r#"
            INSERT INTO call_sessions (call_id, status, created_by)
            VALUES ($1, 'scheduled', $2)
            RETURNING id, call_id, started_at, ended_at, status, created_by, created_at, updated_at
            "#,
            call_id,
            created_by
        )
        .fetch_one(&*self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        Ok(call_session)
    }

    // Start a call session
    pub async fn start_call_session(&self, call_id: &str) -> Result<CallSession, AppError> {
        let now = Utc::now();

        let call_session = sqlx::query_as!(
            CallSession,
            r#"
            UPDATE call_sessions
            SET status = 'active', started_at = $1, updated_at = $1
            WHERE call_id = $2 AND status = 'scheduled'
            RETURNING id, call_id, started_at, ended_at, status, created_by, created_at, updated_at
            "#,
            now,
            call_id
        )
        .fetch_one(&*self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        Ok(call_session)
    }

    // End a call session
    pub async fn end_call_session(&self, call_id: &str) -> Result<CallSession, AppError> {
        let now = Utc::now();

        // Start a transaction
        let mut tx = self
            .pool
            .begin()
            .await
            .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        // Update call session
        let call_session = sqlx::query_as!(
            CallSession,
            r#"
            UPDATE call_sessions
            SET status = 'ended', ended_at = $1, updated_at = $1
            WHERE call_id = $2 AND status = 'active'
            RETURNING id, call_id, started_at, ended_at, status, created_by, created_at, updated_at
            "#,
            now,
            call_id
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        // Calculate duration in seconds
        let duration = match (call_session.started_at, call_session.ended_at) {
            (Some(start), Some(end)) => {
                let duration = end.signed_duration_since(start);
                Some(duration.num_seconds() as i32)
            }
            _ => None,
        };

        // Get participant count
        let participant_count = sqlx::query_scalar!(
            r#"
            SELECT COUNT(*) as "count!"
            FROM call_participants
            WHERE call_session_id = $1
            "#,
            call_session.id
        )
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        // Create call history entry
        sqlx::query!(
            r#"
            INSERT INTO call_history (call_session_id, duration_seconds, participants_count)
            VALUES ($1, $2, $3)
            "#,
            call_session.id,
            duration,
            participant_count as i32
        )
        .execute(&mut *tx)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        // Commit the transaction
        tx.commit()
            .await
            .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        Ok(call_session)
    }

    // Get call session by ID
    pub async fn get_call_session_by_id(&self, call_id: &str) -> Result<CallSession, AppError> {
        let call_session = sqlx::query_as!(
            CallSession,
            r#"
            SELECT id, call_id, started_at, ended_at, status, created_by, created_at, updated_at
            FROM call_sessions
            WHERE call_id = $1
            "#,
            call_id
        )
        .fetch_one(&*self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        Ok(call_session)
    }

    /// Get a call by its primary ID (UUID). This is useful when validating
    /// references from other tables that hold a foreign key to calls.id.
    pub async fn get_call_by_id(&self, id: Uuid) -> Result<Call, AppError> {
        let call = sqlx::query_as!(
            Call,
            r#"
            SELECT
                id,
                caller_id,
                callee_id,
                call_type,
                channel_id,
                token,
                status,
                store_id,
                intent_type as "intent_type: _",
                request_description,
                urgency_level as "urgency_level: _",
                is_one_time,
                location_type as "location_type: _",
                frequency_type as "frequency_type: _",
                questionnaire_confirmed,
                created_at
            FROM calls
            WHERE id = $1
            "#,
            id
        )
        .fetch_one(&*self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        Ok(call)
    }

    // Add participant to a call
    pub async fn join_call(
        &self,
        call_id: &str,
        user_id: Uuid,
    ) -> Result<CallParticipant, AppError> {
        // Get call session
        let call_session = self.get_call_session_by_id(call_id).await?;

        if call_session.status != "active" && call_session.status != "scheduled" {
            return Err(AppError::BadRequestError(
                "Call session is not available".to_string(),
            ));
        }

        // If call is scheduled, start it
        if call_session.status == "scheduled" {
            self.start_call_session(call_id).await?;
        }

        let now = Utc::now();

        // Check if user is already in the call
        let existing_participant = sqlx::query_as!(
            CallParticipant,
            r#"
            SELECT id, call_session_id, user_id, joined_at, left_at, status, created_at, updated_at
            FROM call_participants
            WHERE call_session_id = $1 AND user_id = $2 AND (left_at IS NULL OR status = 'connected')
            "#,
            call_session.id,
            user_id
        )
        .fetch_optional(&*self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        // If participant already exists, update the record
        if let Some(participant) = existing_participant {
            let updated_participant = sqlx::query_as!(
                CallParticipant,
                r#"
                UPDATE call_participants
                SET status = 'connected', joined_at = $1, left_at = NULL, updated_at = $1
                WHERE id = $2
                RETURNING id, call_session_id, user_id, joined_at, left_at, status, created_at, updated_at
                "#,
                now,
                participant.id
            )
            .fetch_one(&*self.pool)
            .await
            .map_err(|e| AppError::DatabaseError(e.to_string()))?;

            // Store participant data in Redis
            self.store_participant_in_redis(&updated_participant, call_id)
                .await?;

            return Ok(updated_participant);
        }

        // Create a new participant record
        let participant = sqlx::query_as!(
            CallParticipant,
            r#"
            INSERT INTO call_participants (call_session_id, user_id, joined_at, status)
            VALUES ($1, $2, $3, 'connected')
            RETURNING id, call_session_id, user_id, joined_at, left_at, status, created_at, updated_at
            "#,
            call_session.id,
            user_id,
            now
        )
        .fetch_one(&*self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        // Store participant data in Redis
        self.store_participant_in_redis(&participant, call_id)
            .await?;

        Ok(participant)
    }

    // Participant leaves a call
    pub async fn leave_call(
        &self,
        call_id: &str,
        user_id: Uuid,
    ) -> Result<CallParticipant, AppError> {
        // Get call session
        let call_session = self.get_call_session_by_id(call_id).await?;

        let now = Utc::now();

        // Update participant record
        let participant = sqlx::query_as!(
            CallParticipant,
            r#"
            UPDATE call_participants
            SET status = 'disconnected', left_at = $1, updated_at = $1
            WHERE call_session_id = $2 AND user_id = $3 AND status = 'connected'
            RETURNING id, call_session_id, user_id, joined_at, left_at, status, created_at, updated_at
            "#,
            now,
            call_session.id,
            user_id
        )
        .fetch_one(&*self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        // Remove from Redis
        let redis_key = format!("call:participant:{}:{}", call_id, user_id);
        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| AppError::RedisError(e.to_string()))?;
        let _: () = conn
            .del(redis_key)
            .map_err(|e| AppError::RedisError(e.to_string()))?;

        // Check if there are any participants left
        let active_participants = sqlx::query_scalar!(
            r#"
            SELECT COUNT(*) as "count!"
            FROM call_participants
            WHERE call_session_id = $1 AND status = 'connected'
            "#,
            call_session.id
        )
        .fetch_one(&*self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        // If no participants are left and call is active, end the call
        if active_participants == 0 && call_session.status == "active" {
            self.end_call_session(call_id).await?;
        }

        Ok(participant)
    }

    // Store participant data in Redis with 1 year expiration
    async fn store_participant_in_redis(
        &self,
        participant: &CallParticipant,
        call_id: &str,
    ) -> Result<(), AppError> {
        let joined_at = participant.joined_at.unwrap_or_else(Utc::now).timestamp();

        let redis_participant = CallParticipantRedis {
            user_id: participant.user_id.to_string(),
            call_id: call_id.to_string(),
            joined_at,
            status: participant.status.clone(),
        };

        let redis_key = format!("call:participant:{}:{}", call_id, participant.user_id);
        let serialized = serde_json::to_string(&redis_participant)
            .map_err(|e| AppError::SerializationError(e.to_string()))?;

        let mut conn = self
            .redis
            .get_connection()
            .map_err(|e| AppError::RedisError(e.to_string()))?;

        // Set with 1 year expiration (in seconds)
        let one_year_seconds = 60 * 60 * 24 * 365;
        let _: () = conn
            .set_ex(redis_key, serialized, one_year_seconds)
            .map_err(|e| AppError::RedisError(e.to_string()))?;

        Ok(())
    }

    // Get active participants for a call
    pub async fn get_active_participants(
        &self,
        call_id: &str,
    ) -> Result<Vec<CallParticipant>, AppError> {
        // Get call session
        let call_session = self.get_call_session_by_id(call_id).await?;

        let participants = sqlx::query_as!(
            CallParticipant,
            r#"
            SELECT id, call_session_id, user_id, joined_at, left_at, status, created_at, updated_at
            FROM call_participants
            WHERE call_session_id = $1 AND status = 'connected'
            ORDER BY joined_at
            "#,
            call_session.id
        )
        .fetch_all(&*self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        Ok(participants)
    }

    // Get call history for a user
    pub async fn get_user_call_history(
        &self,
        user_id: Uuid,
    ) -> Result<Vec<CallSessionWithDetails>, AppError> {
        // Get all call sessions where the user was a participant
        let call_histories = sqlx::query!(
            r#"
            SELECT
                cs.id,
                cs.call_id,
                cs.started_at,
                cs.ended_at,
                cs.status,
                cs.created_by,
                cs.created_at,
                cs.updated_at,
                ch.duration_seconds,
                ch.participants_count
            FROM call_sessions cs
            JOIN call_participants cp ON cs.id = cp.call_session_id
            LEFT JOIN call_history ch ON cs.id = ch.call_session_id
            WHERE cp.user_id = $1
            ORDER BY cs.created_at DESC
            "#,
            user_id
        )
        .fetch_all(&*self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        let result = call_histories
            .into_iter()
            .map(|row| CallSessionWithDetails {
                call_session: CallSession {
                    id: row.id,
                    call_id: row.call_id,
                    started_at: row.started_at,
                    ended_at: row.ended_at,
                    status: row.status,
                    created_by: row.created_by,
                    created_at: row.created_at,
                    updated_at: row.updated_at,
                },
                duration_seconds: row.duration_seconds,
                participants_count: row.participants_count,
            })
            .collect();

        Ok(result)
    }

    /// Insert a new call record for WebSocket signaling
    pub async fn insert_call(
        &self,
        caller_id: &str,
        callee_id: &str,
        call_type: &str,
        channel_id: &str,
        token: &str,
        store_id: Option<&str>,
        intent_type: Option<&str>,
        request_description: Option<&str>,
        urgency_level: Option<&str>,
        is_one_time: Option<bool>,
        location_type: Option<&str>,
        frequency_type: Option<&str>,
        questionnaire_confirmed: bool,
    ) -> Result<Call, AppError> {
        let status = "pending".to_string();
        log::info!(
            "Inserting call: caller_id={}, callee_id={}, call_type={}, channel_id={}, token={}, store_id={:?}",
            caller_id,
            callee_id,
            call_type,
            channel_id,
            token,
            store_id
        );

        // Parse enum types
        let intent_type_enum: Option<crate::models::call::call::CallIntentType> = intent_type
            .and_then(|s| match s {
                "browsing_inquiry" => {
                    Some(crate::models::call::call::CallIntentType::BrowsingInquiry)
                }
                "ready_to_buy" => Some(crate::models::call::call::CallIntentType::ReadyToBuy),
                "enquiry" => Some(crate::models::call::call::CallIntentType::Enquiry),
                _ => None,
            });

        let urgency_level_enum: Option<crate::models::call::call::CallUrgencyLevel> = urgency_level
            .and_then(|s| match s {
                "very_urgent" => Some(crate::models::call::call::CallUrgencyLevel::VeryUrgent),
                "somewhat_urgent" => {
                    Some(crate::models::call::call::CallUrgencyLevel::SomewhatUrgent)
                }
                "not_urgent" => Some(crate::models::call::call::CallUrgencyLevel::NotUrgent),
                _ => None,
            });

        let location_type_enum: Option<crate::models::call::call::CallLocationType> = location_type
            .and_then(|s| match s {
                "home" => Some(crate::models::call::call::CallLocationType::Home),
                "office" => Some(crate::models::call::call::CallLocationType::Office),
                "other" => Some(crate::models::call::call::CallLocationType::Other),
                _ => None,
            });

        let frequency_type_enum: Option<crate::models::call::call::CallFrequencyType> =
            frequency_type.and_then(|s| match s {
                "once" => Some(crate::models::call::call::CallFrequencyType::Once),
                "occasionally" => Some(crate::models::call::call::CallFrequencyType::Occasionally),
                "very_often" => Some(crate::models::call::call::CallFrequencyType::VeryOften),
                _ => None,
            });

        let rec = sqlx::query_as!(
            Call,
            r#"
            INSERT INTO calls (caller_id, callee_id, call_type, channel_id, token, status, store_id, 
                              intent_type, request_description, urgency_level, is_one_time, 
                              location_type, frequency_type, questionnaire_confirmed)
            VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)
            RETURNING id, caller_id, callee_id, call_type, channel_id, token, status, store_id, 
                      intent_type as "intent_type: _", request_description, urgency_level as "urgency_level: _", 
                      is_one_time, location_type as "location_type: _", frequency_type as "frequency_type: _", 
                      questionnaire_confirmed, created_at
            "#,
            caller_id,
            callee_id,
            call_type,
            channel_id,
            token,
            status,
            store_id,
            intent_type_enum as Option<crate::models::call::call::CallIntentType>,
            request_description,
            urgency_level_enum as Option<crate::models::call::call::CallUrgencyLevel>,
            is_one_time,
            location_type_enum as Option<crate::models::call::call::CallLocationType>,
            frequency_type_enum as Option<crate::models::call::call::CallFrequencyType>,
            questionnaire_confirmed
        )
        .fetch_one(&*self.pool)
        .await
        .map_err(|e| {
            log::error!("Failed to insert call: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;
        log::info!(
            "Call inserted successfully: id={}, channel_id={}",
            rec.id,
            rec.channel_id
        );
        Ok(rec)
    }

    /// Update call status
    pub async fn update_call_status(&self, channel_id: &str, status: &str) -> Result<(), AppError> {
        log::info!(
            "Updating call status: channel_id={}, status={}",
            channel_id,
            status
        );

        // For "accepted" status, use atomic update to prevent race condition
        // Only update if status is still "ringing" (first person to accept wins)
        if status == "accepted" {
            let result = sqlx::query!(
                r#"
                UPDATE calls SET status = $1 
                WHERE channel_id = $2 AND status = 'ringing'
                "#,
                status,
                channel_id
            )
            .execute(&*self.pool)
            .await
            .map_err(|e| {
                log::error!("Failed to update call status: {}", e);
                AppError::DatabaseError(e.to_string())
            })?;

            if result.rows_affected() == 0 {
                log::warn!(
                    "Call status update failed - call may have already been accepted or ended: channel_id={}",
                    channel_id
                );
                // Return error to indicate the call was already accepted/ended
                return Err(AppError::ValidationError(
                    "Call has already been accepted or ended".to_string(),
                ));
            }
        } else {
            // For other statuses (declined, ended), update normally
            sqlx::query!(
                r#"
                UPDATE calls SET status = $1 WHERE channel_id = $2
                "#,
                status,
                channel_id
            )
            .execute(&*self.pool)
            .await
            .map_err(|e| {
                log::error!("Failed to update call status: {}", e);
                AppError::DatabaseError(e.to_string())
            })?;
        }

        log::info!(
            "Call status updated: channel_id={}, status={}",
            channel_id,
            status
        );
        Ok(())
    }

    /// Decline a call on behalf of a single recipient only.
    ///
    /// Unlike `update_call_status(channel_id, "declined")` (which updates every
    /// row sharing the channel_id), this scopes the update to just the
    /// declining callee's row — so when a store call is ringing on multiple
    /// team members, one person declining doesn't end the call for the rest.
    ///
    /// Returns `true` if every recipient for this channel has now declined
    /// (i.e. nobody is still ringing and nobody accepted) — the caller should
    /// be notified the call ended. Returns `false` if other recipients are
    /// still ringing or the call was already accepted/ended.
    pub async fn decline_call(
        &self,
        channel_id: &str,
        callee_id: &str,
    ) -> Result<bool, AppError> {
        let result = sqlx::query(
            r#"
            UPDATE calls SET status = 'declined'
            WHERE channel_id = $1 AND callee_id = $2 AND status = 'ringing'
            "#,
        )
        .bind(channel_id)
        .bind(callee_id)
        .execute(&*self.pool)
        .await
        .map_err(|e| {
            log::error!("Failed to decline call for callee {}: {}", callee_id, e);
            AppError::DatabaseError(e.to_string())
        })?;

        if result.rows_affected() == 0 {
            log::info!(
                "decline_call: no ringing row for channel_id={}, callee_id={} (already accepted/declined/ended)",
                channel_id, callee_id
            );
        }

        let still_ringing: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM calls WHERE channel_id = $1 AND status = 'ringing')",
        )
        .bind(channel_id)
        .fetch_one(&*self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        let any_accepted: bool = sqlx::query_scalar(
            "SELECT EXISTS(SELECT 1 FROM calls WHERE channel_id = $1 AND status = 'accepted')",
        )
        .bind(channel_id)
        .fetch_one(&*self.pool)
        .await
        .map_err(|e| AppError::DatabaseError(e.to_string()))?;

        let all_declined = !still_ringing && !any_accepted;

        log::info!(
            "decline_call: channel_id={}, callee_id={} declined — all_declined={}",
            channel_id, callee_id, all_declined
        );

        Ok(all_declined)
    }

    /// Get call by channel_id
    pub async fn get_call_by_channel_id(&self, channel_id: &str) -> Result<Call, AppError> {
        log::info!("Fetching call by channel_id: {}", channel_id);
        let rec = sqlx::query_as!(
            Call,
            r#"
            SELECT id, caller_id, callee_id, call_type, channel_id, token, status, store_id, 
                   intent_type as "intent_type: _", request_description, urgency_level as "urgency_level: _", 
                   is_one_time, location_type as "location_type: _", frequency_type as "frequency_type: _", 
                   questionnaire_confirmed, created_at
            FROM calls WHERE channel_id = $1
            "#,
            channel_id
        )
        .fetch_one(&*self.pool)
        .await
        .map_err(|e| {
            log::error!("Failed to fetch call by channel_id {}: {}", channel_id, e);
            AppError::DatabaseError(e.to_string())
        })?;
        log::info!("Call fetched: id={}, channel_id={}", rec.id, rec.channel_id);
        Ok(rec)
    }
}

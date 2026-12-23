use crate::config::Config;
use crate::errors::AppError;
use crate::models::call::routing_session::{RoutingSession, SessionStatus};
use crate::models::call::{
    call::{CallFrequencyType, CallIntentType, CallLocationType, CallUrgencyLevel},
    QuestionnaireData,
};
use log::{error, info};
use sqlx::{Pool, Postgres};
use uuid::Uuid;

#[derive(Clone)]
pub struct RoutingSessionService {
    db: Pool<Postgres>,
    config: Config,
}

impl RoutingSessionService {
    pub fn new(db: Pool<Postgres>, config: Config) -> Self {
        Self { db, config }
    }

    /// Create a new routing session
    pub async fn create_session(
        &self,
        customer_id: Uuid,
        channel_id: String,
        keyword_id: Option<i32>,
        category_id: Option<i32>,
        questionnaire: &QuestionnaireData,
    ) -> Result<RoutingSession, AppError> {
        info!(
            "Creating routing session for customer {}, channel {}",
            customer_id, channel_id
        );

        // Parse enum types
        let intent_type = self.parse_intent_type(&questionnaire.intent_type)?;
        let urgency_level = self.parse_urgency_level(&questionnaire.urgency_level)?;
        let location_type = questionnaire
            .location_type
            .as_ref()
            .map(|lt| self.parse_location_type(lt))
            .transpose()?;
        let frequency_type = self.parse_frequency_type(&questionnaire.frequency_type)?;

        let session = sqlx::query_as::<_, RoutingSession>(
            r#"
            INSERT INTO routing_sessions (
                customer_id,
                channel_id,
                keyword_id,
                category_id,
                status,
                intent_type,
                request_description,
                urgency_level,
                is_one_time,
                location_type,
                frequency_type,
                call_request_images
            ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)
            RETURNING *
            "#,
        )
        .bind(customer_id)
        .bind(&channel_id)
        .bind(keyword_id)
        .bind(category_id)
        .bind(SessionStatus::Ringing.to_string())
        .bind(intent_type)
        .bind(&questionnaire.request_description)
        .bind(urgency_level)
        .bind(questionnaire.is_one_time)
        .bind(location_type)
        .bind(frequency_type)
        .bind(&questionnaire.call_request_images)
        .fetch_one(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to create routing session: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        info!("Created routing session: {}", session.id);
        Ok(session)
    }

    /// Get session by channel_id
    pub async fn get_session_by_channel(
        &self,
        channel_id: &str,
    ) -> Result<Option<RoutingSession>, AppError> {
        let session = sqlx::query_as::<_, RoutingSession>(
            "SELECT * FROM routing_sessions WHERE channel_id = $1",
        )
        .bind(channel_id)
        .fetch_optional(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to get routing session by channel: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(session)
    }

    /// Get session by batch_id
    pub async fn get_session_by_batch_id(
        &self,
        batch_id: Uuid,
    ) -> Result<Option<RoutingSession>, AppError> {
        let session = sqlx::query_as::<_, RoutingSession>(
            "SELECT * FROM routing_sessions WHERE batch_id = $1",
        )
        .bind(batch_id)
        .fetch_optional(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to get routing session by batch_id: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(session)
    }

    /// Activate a PREVIEWED batch by setting channel_id and starting dispatch
    pub async fn activate_batch(
        &self,
        session_id: Uuid,
        channel_id: String,
        questionnaire: &QuestionnaireData,
    ) -> Result<RoutingSession, AppError> {
        info!("Activating batch session {} with channel {}", session_id, channel_id);

        // Parse enum types
        let intent_type = self.parse_intent_type(&questionnaire.intent_type)?;
        let urgency_level = self.parse_urgency_level(&questionnaire.urgency_level)?;
        let location_type = questionnaire
            .location_type
            .as_ref()
            .map(|lt| self.parse_location_type(lt))
            .transpose()?;
        let frequency_type = self.parse_frequency_type(&questionnaire.frequency_type)?;

        let session = sqlx::query_as::<_, RoutingSession>(
            r#"
            UPDATE routing_sessions 
            SET channel_id = $1,
                status = 'RINGING',
                intent_type = $2,
                request_description = $3,
                urgency_level = $4,
                is_one_time = $5,
                location_type = $6,
                frequency_type = $7,
                call_request_images = $8,
                revision = revision + 1,
                questionnaire_revision = questionnaire_revision + 1,
                updated_at = NOW()
            WHERE id = $9
            RETURNING *
            "#,
        )
        .bind(&channel_id)
        .bind(intent_type)
        .bind(&questionnaire.request_description)
        .bind(urgency_level)
        .bind(questionnaire.is_one_time)
        .bind(location_type)
        .bind(frequency_type)
        .bind(&questionnaire.call_request_images)
        .bind(session_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to activate batch: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        info!("Batch activated: session_id={}, revision={}", session.id, session.revision);
        Ok(session)
    }

    /// Increment revision counter
    pub async fn increment_revision(&self, session_id: Uuid) -> Result<i32, AppError> {
        let new_revision: i32 = sqlx::query_scalar(
            "UPDATE routing_sessions SET revision = revision + 1, updated_at = NOW() WHERE id = $1 RETURNING revision"
        )
        .bind(session_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to increment revision: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(new_revision)
    }

    /// Set accepted attempt
    pub async fn set_accepted_attempt(
        &self,
        session_id: Uuid,
        attempt_id: Uuid,
    ) -> Result<(), AppError> {
        sqlx::query(
            r#"
            UPDATE routing_sessions 
            SET accepted_attempt_id = $1,
                status = 'CONNECTED',
                terminal_reason = 'accepted',
                finished_at = NOW(),
                updated_at = NOW()
            WHERE id = $2
            "#,
        )
        .bind(attempt_id)
        .bind(session_id)
        .execute(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to set accepted attempt: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(())
    }

    /// Set terminal reason when batch exhausted
    pub async fn set_terminal_reason(
        &self,
        session_id: Uuid,
        reason: &str,
    ) -> Result<(), AppError> {
        info!("Setting terminal reason for session {}: {}", session_id, reason);

        sqlx::query(
            r#"
            UPDATE routing_sessions 
            SET terminal_reason = $1,
                status = 'EXHAUSTED',
                finished_at = NOW(),
                updated_at = NOW()
            WHERE id = $2
            "#,
        )
        .bind(reason)
        .bind(session_id)
        .execute(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to set terminal reason: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(())
    }

    /// Get session by ID
    pub async fn get_session_by_id(&self, session_id: Uuid) -> Result<RoutingSession, AppError> {
        let session = sqlx::query_as::<_, RoutingSession>(
            "SELECT * FROM routing_sessions WHERE id = $1",
        )
        .bind(session_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to get routing session by ID: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(session)
    }

    /// Update session status
    pub async fn update_status(
        &self,
        session_id: Uuid,
        new_status: SessionStatus,
    ) -> Result<(), AppError> {
        info!(
            "Updating routing session {} status to {}",
            session_id, new_status
        );

        sqlx::query(
            r#"
            UPDATE routing_sessions 
            SET status = $1, updated_at = NOW()
            WHERE id = $2
            "#,
        )
        .bind(new_status.to_string())
        .bind(session_id)
        .execute(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to update routing session status: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(())
    }

    /// Update current vendor being tried
    pub async fn update_current_vendor(
        &self,
        session_id: Uuid,
        store_id: Uuid,
        position: i32,
    ) -> Result<(), AppError> {
        info!(
            "Updating routing session {} current vendor to store {} (position {})",
            session_id, store_id, position
        );

        sqlx::query(
            r#"
            UPDATE routing_sessions 
            SET current_vendor_store_id = $1, 
                current_vendor_position = $2,
                updated_at = NOW()
            WHERE id = $3
            "#,
        )
        .bind(store_id)
        .bind(position)
        .bind(session_id)
        .execute(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to update current vendor: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(())
    }

    /// Finish session with final status
    pub async fn finish_session(
        &self,
        session_id: Uuid,
        final_status: SessionStatus,
    ) -> Result<(), AppError> {
        info!(
            "Finishing routing session {} with status {}",
            session_id, final_status
        );

        sqlx::query(
            r#"
            UPDATE routing_sessions 
            SET status = $1, 
                finished_at = NOW(),
                updated_at = NOW()
            WHERE id = $2
            "#,
        )
        .bind(final_status.to_string())
        .bind(session_id)
        .execute(&self.db)
        .await
        .map_err(|e| {
            error!("Failed to finish routing session: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        Ok(())
    }

    /// Cancel session
    pub async fn cancel_session(&self, session_id: Uuid) -> Result<(), AppError> {
        self.finish_session(session_id, SessionStatus::Cancelled)
            .await
    }

    // Helper methods to parse enum types
    fn parse_intent_type(&self, intent: &str) -> Result<CallIntentType, AppError> {
        match intent {
            "browsing_inquiry" => Ok(CallIntentType::BrowsingInquiry),
            "ready_to_buy" => Ok(CallIntentType::ReadyToBuy),
            "enquiry" => Ok(CallIntentType::Enquiry),
            _ => Err(AppError::ValidationError(format!(
                "Invalid intent_type: {}",
                intent
            ))),
        }
    }

    fn parse_urgency_level(&self, urgency: &str) -> Result<CallUrgencyLevel, AppError> {
        match urgency {
            "very_urgent" => Ok(CallUrgencyLevel::VeryUrgent),
            "somewhat_urgent" => Ok(CallUrgencyLevel::SomewhatUrgent),
            "not_urgent" => Ok(CallUrgencyLevel::NotUrgent),
            _ => Err(AppError::ValidationError(format!(
                "Invalid urgency_level: {}",
                urgency
            ))),
        }
    }

    fn parse_location_type(&self, location: &str) -> Result<CallLocationType, AppError> {
        match location {
            "home" => Ok(CallLocationType::Home),
            "office" => Ok(CallLocationType::Office),
            "other" => Ok(CallLocationType::Other),
            _ => Err(AppError::ValidationError(format!(
                "Invalid location_type: {}",
                location
            ))),
        }
    }

    fn parse_frequency_type(&self, frequency: &str) -> Result<CallFrequencyType, AppError> {
        match frequency {
            "once" => Ok(CallFrequencyType::Once),
            "occasionally" => Ok(CallFrequencyType::Occasionally),
            "very_often" => Ok(CallFrequencyType::VeryOften),
            _ => Err(AppError::ValidationError(format!(
                "Invalid frequency_type: {}",
                frequency
            ))),
        }
    }
}

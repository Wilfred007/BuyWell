use crate::{
    config::Config,
    errors::AppError,
    models::call::call_settings::{
        CallAvailabilityMode, CallScheduleSlot, CallSettings, CallSettingsDto,
        CreateCallScheduleSlotRequest, UpdateCallSettingsRequest,
    },
};
use chrono::{NaiveTime, Utc};
use log::{error, info};
use sqlx::{Pool, Postgres};
use uuid::Uuid;

#[derive(Clone)]
pub struct CallSettingsService {
    db: Pool<Postgres>,
    config: Config,
}

impl CallSettingsService {
    pub fn new(db: Pool<Postgres>, config: Config) -> Self {
        Self { db, config }
    }

    /// Get call settings for a user
    // Get call settings
    pub async fn get_call_settings(
        &self,
        user_id: Uuid,
    ) -> Result<Option<CallSettingsDto>, AppError> {
        info!("Getting call settings for user_id: {}", user_id);

        // Check if user has at least one active store
        let has_store = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM stores WHERE owner_id = $1 AND status = 'active')",
        )
        .bind(user_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| {
            error!("Database error checking user stores: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        if !has_store {
            return Err(AppError::AuthorizationError(
                "Only users with active stores can access call settings".to_string(),
            ));
        }

        // Get call settings
        let settings =
            sqlx::query_as::<_, CallSettings>("SELECT * FROM call_settings WHERE user_id = $1")
                .bind(user_id)
                .fetch_optional(&self.db)
                .await
                .map_err(|e| {
                    error!("Database error getting call settings: {}", e);
                    AppError::DatabaseError(e.to_string())
                })?;

        if let Some(settings) = settings {
            // Get schedule slots
            let mut slots = sqlx::query_as::<_, CallScheduleSlot>(
                "SELECT * FROM call_schedule_slots WHERE call_settings_id = $1",
            )
            .bind(settings.id)
            .fetch_all(&self.db)
            .await
            .map_err(|e| {
                error!("Database error getting call schedule slots: {}", e);
                AppError::DatabaseError(e.to_string())
            })?;

            // Sort slots by day of week in logical order (Monday through Sunday)
            slots.sort_by(|a, b| {
                let day_order = |day: &str| -> u8 {
                    match day {
                        "Monday" => 1,
                        "Tuesday" => 2,
                        "Wednesday" => 3,
                        "Thursday" => 4,
                        "Friday" => 5,
                        "Saturday" => 6,
                        "Sunday" => 7,
                        _ => 8, // Unknown days (shouldn't happen)
                    }
                };

                day_order(&a.day_of_week).cmp(&day_order(&b.day_of_week))
            });

            Ok(Some(CallSettingsDto::from_models(settings, slots)))
        } else {
            Ok(None)
        }
    }

    /// Create or update call settings for a user
    pub async fn update_call_settings(
        &self,
        user_id: Uuid,
        request: UpdateCallSettingsRequest,
    ) -> Result<CallSettingsDto, AppError> {
        info!("Updating call settings for user_id: {}", user_id);

        // Check if user has at least one active store
        let has_store = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM stores WHERE owner_id = $1 AND status = 'active')",
        )
        .bind(user_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| {
            error!("Database error checking user stores: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        if !has_store {
            return Err(AppError::AuthorizationError(
                "Only users with active stores can update call settings".to_string(),
            ));
        }

        // Start a transaction
        let mut tx = self.db.begin().await.map_err(|e| {
            error!("Failed to start transaction: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        // Check if settings exist
        let settings =
            sqlx::query_as::<_, CallSettings>("SELECT * FROM call_settings WHERE user_id = $1")
                .bind(user_id)
                .fetch_optional(&mut *tx)
                .await
                .map_err(|e| {
                    error!("Database error checking call settings: {}", e);
                    AppError::DatabaseError(e.to_string())
                })?;

        // Create or update settings
        let settings = if let Some(settings) = settings {
            // Update existing settings
            let queue_enabled = request.queue_enabled.unwrap_or(settings.queue_enabled);
            let availability_mode = request
                .availability_mode
                .unwrap_or(settings.availability_mode);
            let calls_muted = request.calls_muted.unwrap_or(settings.calls_muted);
            let call_waiting_enabled = request
                .call_waiting_enabled
                .unwrap_or(settings.call_waiting_enabled);
            let max_queue_size = request.max_queue_size.unwrap_or(settings.max_queue_size);
            let queue_timeout_seconds = request
                .queue_timeout_seconds
                .unwrap_or(settings.queue_timeout_seconds);
            let offline_calls_enabled = request
                .offline_calls_enabled
                .unwrap_or(settings.offline_calls_enabled);

            sqlx::query_as::<_, CallSettings>(
                "UPDATE call_settings 
                SET queue_enabled = $1, availability_mode = $2, calls_muted = $3, 
                    call_waiting_enabled = $4, max_queue_size = $5, queue_timeout_seconds = $6, 
                    offline_calls_enabled = $7, updated_at = $8
                WHERE id = $9
                RETURNING *",
            )
            .bind(queue_enabled)
            .bind(availability_mode)
            .bind(calls_muted)
            .bind(call_waiting_enabled)
            .bind(max_queue_size)
            .bind(queue_timeout_seconds)
            .bind(offline_calls_enabled)
            .bind(Utc::now())
            .bind(settings.id)
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| {
                error!("Database error updating call settings: {}", e);
                AppError::DatabaseError(e.to_string())
            })?
        } else {
            // Create new settings
            let queue_enabled = request.queue_enabled.unwrap_or(false);
            let availability_mode = request
                .availability_mode
                .unwrap_or(CallAvailabilityMode::Disabled);
            let calls_muted = request.calls_muted.unwrap_or(false);
            let call_waiting_enabled = request.call_waiting_enabled.unwrap_or(false);
            let max_queue_size = request.max_queue_size.unwrap_or(4);
            let queue_timeout_seconds = request.queue_timeout_seconds.unwrap_or(120);
            let offline_calls_enabled = request.offline_calls_enabled.unwrap_or(false);

            sqlx::query_as::<_, CallSettings>(
                "INSERT INTO call_settings 
                (user_id, queue_enabled, availability_mode, calls_muted, call_waiting_enabled, max_queue_size, queue_timeout_seconds, offline_calls_enabled)
                VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
                RETURNING *",
            )
            .bind(user_id)
            .bind(queue_enabled)
            .bind(availability_mode)
            .bind(calls_muted)
            .bind(call_waiting_enabled)
            .bind(max_queue_size)
            .bind(queue_timeout_seconds)
            .bind(offline_calls_enabled)
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| {
                error!("Database error creating call settings: {}", e);
                AppError::DatabaseError(e.to_string())
            })?
        };

        // Update schedule slots if provided
        if let Some(slot_requests) = request.schedule_slots {
            // Validate slots: allow up to 2 slots per day, no overlapping times
            let mut day_counts: std::collections::HashMap<
                String,
                Vec<&CreateCallScheduleSlotRequest>,
            > = std::collections::HashMap::new();

            for slot_request in &slot_requests {
                day_counts
                    .entry(slot_request.day_of_week.clone())
                    .or_insert_with(Vec::new)
                    .push(slot_request);
            }

            // Check that no day has more than 2 slots
            for (day, slots) in &day_counts {
                if slots.len() > 2 {
                    return Err(AppError::ValidationError(format!(
                        "Maximum 2 time slots allowed per day. Found {} slots for {}",
                        slots.len(),
                        day
                    )));
                }
            }

            // Check for duplicate and overlapping slots on the same day
            for (day, slots) in &day_counts {
                if slots.len() == 2 {
                    let start1 = Self::parse_time(&slots[0].start_time)?;
                    let end1 = Self::parse_time(&slots[0].end_time)?;
                    let start2 = Self::parse_time(&slots[1].start_time)?;
                    let end2 = Self::parse_time(&slots[1].end_time)?;

                    // Check for duplicate slots (same start and end time)
                    if start1 == start2 && end1 == end2 {
                        return Err(AppError::ValidationError(format!(
                            "Duplicate time slots on {}. Slots must be unique.",
                            day
                        )));
                    }

                    // Check for overlap: two time ranges overlap if start1 < end2 && end1 > start2
                    if start1 < end2 && end1 > start2 {
                        return Err(AppError::ValidationError(format!(
                            "Overlapping time slots on {}. Slots must not overlap.",
                            day
                        )));
                    }
                }
            }

            // Delete existing slots
            sqlx::query("DELETE FROM call_schedule_slots WHERE call_settings_id = $1")
                .bind(settings.id)
                .execute(&mut *tx)
                .await
                .map_err(|e| {
                    error!("Database error deleting call schedule slots: {}", e);
                    AppError::DatabaseError(e.to_string())
                })?;

            // Create new slots
            for slot_request in slot_requests {
                // Validate day of week
                if ![
                    "Monday",
                    "Tuesday",
                    "Wednesday",
                    "Thursday",
                    "Friday",
                    "Saturday",
                    "Sunday",
                ]
                .contains(&slot_request.day_of_week.as_str())
                {
                    return Err(AppError::ValidationError(format!(
                        "Invalid day of week: {}",
                        slot_request.day_of_week
                    )));
                }

                // Parse and validate times
                let start_time = Self::parse_time(&slot_request.start_time)?;
                let end_time = Self::parse_time(&slot_request.end_time)?;

                // Validate start time is before end time
                if start_time >= end_time {
                    return Err(AppError::ValidationError(
                        "Start time must be before end time".to_string(),
                    ));
                }

                // Insert new slot
                sqlx::query(
                    "INSERT INTO call_schedule_slots 
                    (call_settings_id, day_of_week, start_time, end_time)
                    VALUES ($1, $2, $3, $4)",
                )
                .bind(settings.id)
                .bind(&slot_request.day_of_week)
                .bind(start_time)
                .bind(end_time)
                .execute(&mut *tx)
                .await
                .map_err(|e| {
                    error!("Database error creating call schedule slot: {}", e);
                    AppError::DatabaseError(e.to_string())
                })?;
            }
        }

        // Commit transaction
        tx.commit().await.map_err(|e| {
            error!("Failed to commit transaction: {}", e);
            AppError::DatabaseError(e.to_string())
        })?;

        // Get updated settings with slots
        self.get_call_settings(user_id).await?.ok_or_else(|| {
            error!("Failed to retrieve updated call settings");
            AppError::InternalServerError("Failed to retrieve updated call settings".to_string())
        })
    }

    /// Parse time string in format "HH:MM"
    fn parse_time(time_str: &str) -> Result<NaiveTime, AppError> {
        // Validate time format (HH:MM)
        if time_str.len() != 5 || !time_str.contains(':') {
            return Err(AppError::ValidationError(
                "Time must be in HH:MM format".to_string(),
            ));
        }

        let parts: Vec<&str> = time_str.split(':').collect();
        if parts.len() != 2 {
            return Err(AppError::ValidationError(
                "Time must be in HH:MM format".to_string(),
            ));
        }

        // Parse hours and minutes
        let hours = parts[0]
            .parse::<u32>()
            .map_err(|_| AppError::ValidationError("Invalid hours value".to_string()))?;

        let minutes = parts[1]
            .parse::<u32>()
            .map_err(|_| AppError::ValidationError("Invalid minutes value".to_string()))?;

        // Check valid ranges
        if hours >= 24 || minutes >= 60 {
            return Err(AppError::ValidationError(
                "Invalid time values. Hours must be 0-23, minutes must be 0-59".to_string(),
            ));
        }

        // Create NaiveTime
        NaiveTime::from_hms_opt(hours, minutes, 0)
            .ok_or_else(|| AppError::ValidationError("Invalid time format".to_string()))
    }
}

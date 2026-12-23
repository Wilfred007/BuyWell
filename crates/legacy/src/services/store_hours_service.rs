use crate::{
    config::Config,
    errors::AppError,
    models::store::store_hours::{
        CreateStoreScheduleSlotRequest, StoreHoursSettings, StoreHoursSettingsDto,
        StoreScheduleSlot, UpdateStoreHoursRequest,
    },
};
use chrono::{NaiveTime, Utc};
use chrono_tz::Tz;
use log::info;
use sqlx::{Pool, Postgres};
use uuid::Uuid;

#[derive(Clone)]
pub struct StoreHoursService {
    db: Pool<Postgres>,
    config: Config,
}

impl StoreHoursService {
    pub fn new(db: Pool<Postgres>, config: Config) -> Self {
        Self { db, config }
    }

    /// Get store hours for a store
    pub async fn get_store_hours(
        &self,
        store_id: Uuid,
    ) -> Result<Option<StoreHoursSettingsDto>, AppError> {
        let settings = sqlx::query_as::<_, StoreHoursSettings>(
            "SELECT * FROM store_hours_settings WHERE store_id = $1",
        )
        .bind(store_id)
        .fetch_optional(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to fetch store hours: {}", e)))?;

        if let Some(settings) = settings {
            let slots = sqlx::query_as::<_, StoreScheduleSlot>(
                "SELECT * FROM store_schedule_slots WHERE store_hours_settings_id = $1 ORDER BY day_of_week, start_time",
            )
            .bind(settings.id)
            .fetch_all(&self.db)
            .await
            .map_err(|e| {
                AppError::DatabaseError(format!("Failed to fetch schedule slots: {}", e))
            })?;

            Ok(Some(StoreHoursSettingsDto::from_models(settings, slots)))
        } else {
            Ok(None)
        }
    }

    /// Create or update store hours for a store
    pub async fn update_store_hours(
        &self,
        store_id: Uuid,
        user_id: Uuid,
        request: UpdateStoreHoursRequest,
    ) -> Result<StoreHoursSettingsDto, AppError> {
        // Verify user owns the store
        self.verify_store_ownership(store_id, user_id).await?;

        // Validate schedule slots if provided
        if let Some(ref slots) = request.schedule_slots {
            self.validate_schedule_slots(slots)?;
        }

        let mut tx =
            self.db.begin().await.map_err(|e| {
                AppError::DatabaseError(format!("Failed to begin transaction: {}", e))
            })?;

        // Check if settings exist
        let existing_settings = sqlx::query_as::<_, StoreHoursSettings>(
            "SELECT * FROM store_hours_settings WHERE store_id = $1",
        )
        .bind(store_id)
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| {
            AppError::DatabaseError(format!("Failed to check existing settings: {}", e))
        })?;

        let settings = if let Some(mut settings) = existing_settings {
            // Update existing settings
            if let Some(hours_enabled) = request.hours_enabled {
                settings.hours_enabled = hours_enabled;
            }
            if let Some(timezone) = request.timezone {
                settings.timezone = timezone;
            }
            if let Some(auto_close_chats) = request.auto_close_chats {
                settings.auto_close_chats = auto_close_chats;
            }
            settings.updated_at = Utc::now();

            sqlx::query(
                "UPDATE store_hours_settings 
                SET hours_enabled = $1, timezone = $2, auto_close_chats = $3, updated_at = $4
                WHERE id = $5",
            )
            .bind(settings.hours_enabled)
            .bind(&settings.timezone)
            .bind(settings.auto_close_chats)
            .bind(settings.updated_at)
            .bind(settings.id)
            .execute(&mut *tx)
            .await
            .map_err(|e| AppError::DatabaseError(format!("Failed to update settings: {}", e)))?;

            settings
        } else {
            // Create new settings
            let hours_enabled = request.hours_enabled.unwrap_or(false);
            let timezone = request.timezone.unwrap_or_else(|| "UTC".to_string());
            let auto_close_chats = request.auto_close_chats.unwrap_or(false);

            let settings = sqlx::query_as::<_, StoreHoursSettings>(
                "INSERT INTO store_hours_settings (store_id, hours_enabled, timezone, auto_close_chats)
                VALUES ($1, $2, $3, $4)
                RETURNING *",
            )
            .bind(store_id)
            .bind(hours_enabled)
            .bind(&timezone)
            .bind(auto_close_chats)
            .fetch_one(&mut *tx)
            .await
            .map_err(|e| AppError::DatabaseError(format!("Failed to create settings: {}", e)))?;

            settings
        };

        // Handle schedule slots if provided
        if let Some(slots_request) = request.schedule_slots {
            // Delete all existing slots for this settings
            sqlx::query("DELETE FROM store_schedule_slots WHERE store_hours_settings_id = $1")
                .bind(settings.id)
                .execute(&mut *tx)
                .await
                .map_err(|e| {
                    AppError::DatabaseError(format!("Failed to delete old slots: {}", e))
                })?;

            // Insert new slots
            for slot in slots_request {
                let start_time = Self::parse_time(&slot.start_time)?;
                let end_time = Self::parse_time(&slot.end_time)?;

                sqlx::query(
                    "INSERT INTO store_schedule_slots 
                    (store_hours_settings_id, day_of_week, start_time, end_time)
                    VALUES ($1, $2, $3, $4)",
                )
                .bind(settings.id)
                .bind(&slot.day_of_week)
                .bind(start_time)
                .bind(end_time)
                .execute(&mut *tx)
                .await
                .map_err(|e| AppError::DatabaseError(format!("Failed to insert slot: {}", e)))?;
            }
        }

        tx.commit()
            .await
            .map_err(|e| AppError::DatabaseError(format!("Failed to commit transaction: {}", e)))?;

        info!(
            "Updated store hours for store {} by user {}",
            store_id, user_id
        );

        // Fetch and return updated settings
        self.get_store_hours(store_id)
            .await?
            .ok_or_else(|| AppError::DatabaseError("Failed to fetch updated settings".to_string()))
    }

    /// Check if store is currently open
    pub async fn is_store_open_now(&self, store_id: Uuid) -> Result<bool, AppError> {
        let settings = match self.get_store_hours(store_id).await? {
            Some(s) => s,
            None => return Ok(true), // No settings = always open
        };

        // If hours not enabled, store is always open
        if !settings.hours_enabled {
            return Ok(true);
        }

        // Parse timezone
        let tz: Tz = settings.timezone.parse().map_err(|_| {
            AppError::ValidationError(format!("Invalid timezone: {}", settings.timezone))
        })?;

        // Get current time in store's timezone
        let now = Utc::now().with_timezone(&tz);
        let current_day = now.format("%A").to_string(); // e.g., "Monday"
        let current_time = now.time();

        // Check if current time falls within any slot for today
        for slot in settings.schedule_slots {
            if slot.day_of_week == current_day {
                let start_time = NaiveTime::parse_from_str(&slot.start_time, "%H:%M")
                    .map_err(|e| AppError::ValidationError(format!("Invalid start time: {}", e)))?;
                let end_time = NaiveTime::parse_from_str(&slot.end_time, "%H:%M")
                    .map_err(|e| AppError::ValidationError(format!("Invalid end time: {}", e)))?;

                if current_time >= start_time && current_time < end_time {
                    return Ok(true);
                }
            }
        }

        Ok(false)
    }

    /// Parse time string in format "HH:MM"
    fn parse_time(time_str: &str) -> Result<NaiveTime, AppError> {
        NaiveTime::parse_from_str(time_str, "%H:%M")
            .map_err(|_| AppError::ValidationError(format!("Invalid time format: {}", time_str)))
    }

    /// Validate schedule slots
    fn validate_schedule_slots(
        &self,
        slots: &[CreateStoreScheduleSlotRequest],
    ) -> Result<(), AppError> {
        let valid_days = [
            "Monday",
            "Tuesday",
            "Wednesday",
            "Thursday",
            "Friday",
            "Saturday",
            "Sunday",
        ];

        for slot in slots {
            // Validate day of week
            if !valid_days.contains(&slot.day_of_week.as_str()) {
                return Err(AppError::ValidationError(format!(
                    "Invalid day of week: {}",
                    slot.day_of_week
                )));
            }

            // Validate time format and range
            let start_time = Self::parse_time(&slot.start_time)?;
            let end_time = Self::parse_time(&slot.end_time)?;

            if start_time >= end_time {
                return Err(AppError::ValidationError(
                    "Start time must be before end time".to_string(),
                ));
            }
        }

        // Group slots by day and validate
        let mut day_counts: std::collections::HashMap<
            String,
            Vec<&CreateStoreScheduleSlotRequest>,
        > = std::collections::HashMap::new();

        for slot in slots {
            day_counts
                .entry(slot.day_of_week.clone())
                .or_insert_with(Vec::new)
                .push(slot);
        }

        // Check that no day has more than 2 slots
        for (day, day_slots) in &day_counts {
            if day_slots.len() > 2 {
                return Err(AppError::ValidationError(format!(
                    "Maximum 2 time slots allowed per day. Found {} slots for {}",
                    day_slots.len(),
                    day
                )));
            }
        }

        // Check for duplicate and overlapping slots on the same day
        for (day, day_slots) in &day_counts {
            if day_slots.len() == 2 {
                let start1 = Self::parse_time(&day_slots[0].start_time)?;
                let end1 = Self::parse_time(&day_slots[0].end_time)?;
                let start2 = Self::parse_time(&day_slots[1].start_time)?;
                let end2 = Self::parse_time(&day_slots[1].end_time)?;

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

        Ok(())
    }

    /// Verify user owns the store
    async fn verify_store_ownership(&self, store_id: Uuid, user_id: Uuid) -> Result<(), AppError> {
        let store_exists = sqlx::query_scalar::<_, bool>(
            "SELECT EXISTS(SELECT 1 FROM stores WHERE id = $1 AND owner_id = $2)",
        )
        .bind(store_id)
        .bind(user_id)
        .fetch_one(&self.db)
        .await
        .map_err(|e| AppError::DatabaseError(format!("Failed to verify store ownership: {}", e)))?;

        if !store_exists {
            return Err(AppError::ForbiddenError(
                "You don't have permission to modify this store".to_string(),
            ));
        }

        Ok(())
    }
}

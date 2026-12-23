use chrono::{DateTime, NaiveTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Store hours settings model for database operations
#[derive(Debug, Serialize, Deserialize, sqlx::FromRow, Clone)]
pub struct StoreHoursSettings {
    pub id: Uuid,
    pub store_id: Uuid,
    pub hours_enabled: bool,
    pub timezone: String,
    pub auto_close_chats: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Store schedule slot model for database operations
#[derive(Debug, Serialize, Deserialize, sqlx::FromRow, Clone)]
pub struct StoreScheduleSlot {
    pub id: Uuid,
    pub store_hours_settings_id: Uuid,
    pub day_of_week: String,
    pub start_time: NaiveTime,
    pub end_time: NaiveTime,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// DTO for store hours settings with schedule slots
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct StoreHoursSettingsDto {
    pub id: Uuid,
    pub store_id: Uuid,
    pub hours_enabled: bool,
    pub timezone: String,
    pub auto_close_chats: bool,
    pub schedule_slots: Vec<StoreScheduleSlotDto>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// DTO for store schedule slot
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct StoreScheduleSlotDto {
    pub id: Uuid,
    pub day_of_week: String,
    pub start_time: String, // Format: "HH:MM"
    pub end_time: String,   // Format: "HH:MM"
}

/// Request to update store hours settings
#[derive(Debug, Deserialize)]
pub struct UpdateStoreHoursRequest {
    pub hours_enabled: Option<bool>,
    pub timezone: Option<String>,
    pub auto_close_chats: Option<bool>,
    pub schedule_slots: Option<Vec<CreateStoreScheduleSlotRequest>>,
}

/// Request to create a store schedule slot
#[derive(Debug, Deserialize, Clone)]
pub struct CreateStoreScheduleSlotRequest {
    pub day_of_week: String,
    pub start_time: String, // Format: "HH:MM"
    pub end_time: String,   // Format: "HH:MM"
}

impl StoreHoursSettingsDto {
    /// Convert database models to DTO
    pub fn from_models(settings: StoreHoursSettings, slots: Vec<StoreScheduleSlot>) -> Self {
        Self {
            id: settings.id,
            store_id: settings.store_id,
            hours_enabled: settings.hours_enabled,
            timezone: settings.timezone,
            auto_close_chats: settings.auto_close_chats,
            schedule_slots: slots
                .into_iter()
                .map(|slot| StoreScheduleSlotDto {
                    id: slot.id,
                    day_of_week: slot.day_of_week,
                    start_time: slot.start_time.format("%H:%M").to_string(),
                    end_time: slot.end_time.format("%H:%M").to_string(),
                })
                .collect(),
            created_at: settings.created_at,
            updated_at: settings.updated_at,
        }
    }
}

use chrono::{DateTime, NaiveTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Call availability mode enum
#[derive(Debug, Serialize, Deserialize, sqlx::Type, PartialEq, Eq, Copy, Clone)]
#[sqlx(type_name = "call_availability_mode", rename_all = "snake_case")]
#[serde(rename_all = "snake_case")]
pub enum CallAvailabilityMode {
    Always,      // Accept calls regardless of online status
    OnlineOnly,  // Accept calls only when user is online
    OfflineOnly, // Accept calls only when user is offline
    Disabled,    // Don't accept any calls
}

/// Call settings model for database operations
#[derive(Debug, Serialize, Deserialize, sqlx::FromRow, Clone)]
pub struct CallSettings {
    pub id: Uuid,
    pub user_id: Uuid,
    pub queue_enabled: bool,
    pub availability_mode: CallAvailabilityMode,
    pub calls_muted: bool,
    pub call_waiting_enabled: bool,
    pub max_queue_size: i32,
    pub queue_timeout_seconds: i32,
    pub offline_calls_enabled: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Call schedule slot model for database operations
#[derive(Debug, Serialize, Deserialize, sqlx::FromRow, Clone)]
pub struct CallScheduleSlot {
    pub id: Uuid,
    pub call_settings_id: Uuid,
    pub day_of_week: String,
    pub start_time: NaiveTime,
    pub end_time: NaiveTime,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// DTO for call settings with schedule slots
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct CallSettingsDto {
    pub id: Uuid,
    pub user_id: Uuid,
    pub queue_enabled: bool,
    pub availability_mode: CallAvailabilityMode,
    pub calls_muted: bool,
    pub call_waiting_enabled: bool,
    pub max_queue_size: i32,
    pub queue_timeout_seconds: i32,
    pub offline_calls_enabled: bool,
    pub schedule_slots: Vec<CallScheduleSlotDto>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// DTO for call schedule slot
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct CallScheduleSlotDto {
    pub id: Uuid,
    pub day_of_week: String,
    pub start_time: String, // Format: "HH:MM"
    pub end_time: String,   // Format: "HH:MM"
}

/// Request to update call settings
#[derive(Debug, Deserialize)]
pub struct UpdateCallSettingsRequest {
    pub queue_enabled: Option<bool>,
    pub availability_mode: Option<CallAvailabilityMode>,
    pub calls_muted: Option<bool>,
    pub call_waiting_enabled: Option<bool>,
    pub max_queue_size: Option<i32>,
    pub queue_timeout_seconds: Option<i32>,
    pub offline_calls_enabled: Option<bool>,
    pub schedule_slots: Option<Vec<CreateCallScheduleSlotRequest>>,
}

/// Request to toggle call mute status
#[derive(Debug, Deserialize)]
pub struct ToggleCallMuteRequest {
    pub muted: bool,
}

/// Request to create a call schedule slot
#[derive(Debug, Deserialize)]
pub struct CreateCallScheduleSlotRequest {
    pub day_of_week: String,
    pub start_time: String, // Format: "HH:MM"
    pub end_time: String,   // Format: "HH:MM"
}

impl CallSettingsDto {
    /// Convert database models to DTO
    pub fn from_models(settings: CallSettings, slots: Vec<CallScheduleSlot>) -> Self {
        Self {
            id: settings.id,
            user_id: settings.user_id,
            queue_enabled: settings.queue_enabled,
            availability_mode: settings.availability_mode,
            calls_muted: settings.calls_muted,
            call_waiting_enabled: settings.call_waiting_enabled,
            max_queue_size: settings.max_queue_size,
            queue_timeout_seconds: settings.queue_timeout_seconds,
            offline_calls_enabled: settings.offline_calls_enabled,
            schedule_slots: slots
                .into_iter()
                .map(|slot| CallScheduleSlotDto {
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

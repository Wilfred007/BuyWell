use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

/// Database model for location sharing sessions
#[derive(Debug, Serialize, Deserialize, FromRow, Clone)]
pub struct LocationSharingSession {
    pub id: Uuid,
    pub conversation_id: Option<Uuid>,
    pub sharer_id: Uuid,
    pub recipient_id: Uuid,
    pub status: String, // 'active', 'paused', 'ended'
    pub started_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
    pub expires_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Location update model (stored in Redis, not database for privacy)
/// This struct is kept for compatibility but location updates are stored in Redis with TTL
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct LocationUpdate {
    pub id: Uuid,
    pub session_id: Uuid,
    pub latitude: f64,
    pub longitude: f64,
    pub accuracy: Option<f64>, // in meters
    pub heading: Option<f64>,  // in degrees (0-360)
    pub speed: Option<f64>,    // in m/s
    pub timestamp: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
}

/// DTO for location sharing session with participant info
#[derive(Debug, Serialize, Deserialize)]
pub struct LocationSharingSessionDto {
    pub id: Uuid,
    pub conversation_id: Option<Uuid>,
    pub sharer_id: Uuid,
    pub recipient_id: Uuid,
    pub status: String,
    pub started_at: DateTime<Utc>,
    pub ended_at: Option<DateTime<Utc>>,
    pub expires_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    // Participant info
    pub sharer_name: Option<String>,
    pub sharer_full_name: Option<String>,
    pub recipient_name: Option<String>,
    pub recipient_full_name: Option<String>,
}

/// DTO for location update
#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct LocationUpdateDto {
    pub id: Uuid,
    pub session_id: Uuid,
    pub latitude: f64,
    pub longitude: f64,
    pub accuracy: Option<f64>,
    pub heading: Option<f64>,
    pub speed: Option<f64>,
    pub timestamp: DateTime<Utc>,
}

/// Request DTO for starting location sharing
#[derive(Debug, Deserialize)]
pub struct StartLocationSharingRequest {
    pub recipient_id: Uuid,
    pub conversation_id: Option<Uuid>,
    pub duration_minutes: Option<i32>, // Optional duration in minutes
}

/// Request DTO for sending location update
#[derive(Debug, Deserialize)]
pub struct LocationUpdateRequest {
    pub latitude: f64,
    pub longitude: f64,
    pub accuracy: Option<f64>,
    pub heading: Option<f64>,
    pub speed: Option<f64>,
}

impl From<LocationSharingSession> for LocationSharingSessionDto {
    fn from(session: LocationSharingSession) -> Self {
        Self {
            id: session.id,
            conversation_id: session.conversation_id,
            sharer_id: session.sharer_id,
            recipient_id: session.recipient_id,
            status: session.status,
            started_at: session.started_at,
            ended_at: session.ended_at,
            expires_at: session.expires_at,
            created_at: session.created_at,
            updated_at: session.updated_at,
            sharer_name: None,
            sharer_full_name: None,
            recipient_name: None,
            recipient_full_name: None,
        }
    }
}

impl From<LocationUpdate> for LocationUpdateDto {
    fn from(update: LocationUpdate) -> Self {
        Self {
            id: update.id,
            session_id: update.session_id,
            latitude: update.latitude,
            longitude: update.longitude,
            accuracy: update.accuracy,
            heading: update.heading,
            speed: update.speed,
            timestamp: update.timestamp,
        }
    }
}

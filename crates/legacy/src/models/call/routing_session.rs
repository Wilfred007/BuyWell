use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use sqlx::FromRow;
use uuid::Uuid;

use super::call::{CallFrequencyType, CallIntentType, CallLocationType, CallUrgencyLevel};

/// Routing session status enum
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SessionStatus {
    Ringing,
    Reviewing,
    Connected,
    Cancelled,
    Finished,
}

impl std::fmt::Display for SessionStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SessionStatus::Ringing => write!(f, "RINGING"),
            SessionStatus::Reviewing => write!(f, "REVIEWING"),
            SessionStatus::Connected => write!(f, "CONNECTED"),
            SessionStatus::Cancelled => write!(f, "CANCELLED"),
            SessionStatus::Finished => write!(f, "FINISHED"),
        }
    }
}

impl std::str::FromStr for SessionStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_uppercase().as_str() {
            "RINGING" => Ok(SessionStatus::Ringing),
            "REVIEWING" => Ok(SessionStatus::Reviewing),
            "CONNECTED" => Ok(SessionStatus::Connected),
            "CANCELLED" => Ok(SessionStatus::Cancelled),
            "FINISHED" => Ok(SessionStatus::Finished),
            _ => Err(format!("Invalid session status: {}", s)),
        }
    }
}

/// Vendor queue entry status enum
#[derive(Debug, Serialize, Deserialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum VendorStatus {
    Pending,
    Ringing,
    Reviewing,
    Rejected,
    Accepted,
    Timeout,
    Skipped,
}

impl std::fmt::Display for VendorStatus {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VendorStatus::Pending => write!(f, "PENDING"),
            VendorStatus::Ringing => write!(f, "RINGING"),
            VendorStatus::Reviewing => write!(f, "REVIEWING"),
            VendorStatus::Rejected => write!(f, "REJECTED"),
            VendorStatus::Accepted => write!(f, "ACCEPTED"),
            VendorStatus::Timeout => write!(f, "TIMEOUT"),
            VendorStatus::Skipped => write!(f, "SKIPPED"),
        }
    }
}

impl std::str::FromStr for VendorStatus {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_uppercase().as_str() {
            "PENDING" => Ok(VendorStatus::Pending),
            "RINGING" => Ok(VendorStatus::Ringing),
            "REVIEWING" => Ok(VendorStatus::Reviewing),
            "REJECTED" => Ok(VendorStatus::Rejected),
            "ACCEPTED" => Ok(VendorStatus::Accepted),
            "TIMEOUT" => Ok(VendorStatus::Timeout),
            "SKIPPED" => Ok(VendorStatus::Skipped),
            _ => Err(format!("Invalid vendor status: {}", s)),
        }
    }
}

/// Routing session model
#[derive(Debug, Serialize, Deserialize, FromRow, Clone)]
pub struct RoutingSession {
    pub id: Uuid,
    pub batch_id: Option<Uuid>,
    pub customer_id: Uuid,
    pub channel_id: Option<String>,
    pub keyword_id: Option<Uuid>,
    pub category_id: Option<i32>,
    pub status: String, // Stored as VARCHAR in DB
    pub current_vendor_store_id: Option<Uuid>,
    pub current_vendor_position: Option<i32>,
    pub intent_type: CallIntentType,
    pub request_description: String,
    pub urgency_level: CallUrgencyLevel,
    pub is_one_time: bool,
    pub location_type: Option<CallLocationType>,
    pub frequency_type: CallFrequencyType,
    pub call_request_images: Option<Vec<String>>,
    pub expires_at: Option<DateTime<Utc>>,
    pub revision: i32,
    pub questionnaire_revision: i32,
    pub accepted_attempt_id: Option<Uuid>,
    pub terminal_reason: Option<String>,
    pub call_type: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub finished_at: Option<DateTime<Utc>>,
}

impl RoutingSession {
    /// Get session status as enum
    pub fn get_status(&self) -> Result<SessionStatus, String> {
        self.status.parse()
    }

    /// Check if session is finished
    pub fn is_finished(&self) -> bool {
        matches!(
            self.get_status(),
            Ok(SessionStatus::Connected)
                | Ok(SessionStatus::Cancelled)
                | Ok(SessionStatus::Finished)
        )
    }
}

/// Vendor queue entry model
#[derive(Debug, Serialize, Deserialize, FromRow, Clone)]
pub struct VendorQueueEntry {
    pub id: Uuid,
    pub routing_session_id: Uuid,
    pub attempt_id: Option<Uuid>,
    pub store_id: Uuid,
    pub position: i32,
    pub status: String, // Stored as VARCHAR in DB
    pub rating_score: Option<f64>,
    pub distance_km: Option<f64>,
    pub response_rate: Option<f64>,
    pub snapshot_name: Option<String>,
    pub snapshot_image_url: Option<String>,
    pub accepted_by_user_id: Option<Uuid>,
    pub reason: Option<String>,
    pub ring_started_at: Option<DateTime<Utc>>,
    pub ring_ended_at: Option<DateTime<Utc>>,
    pub timeout_job_id: Option<String>,
    pub timeout_expires_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl VendorQueueEntry {
    /// Get vendor status as enum
    pub fn get_status(&self) -> Result<VendorStatus, String> {
        self.status.parse()
    }

    /// Check if vendor has responded (accepted or rejected)
    pub fn has_responded(&self) -> bool {
        matches!(
            self.get_status(),
            Ok(VendorStatus::Accepted) | Ok(VendorStatus::Rejected)
        )
    }

    /// Check if vendor is still pending response
    pub fn is_pending_response(&self) -> bool {
        matches!(
            self.get_status(),
            Ok(VendorStatus::Ringing) | Ok(VendorStatus::Reviewing)
        )
    }
}

/// Vendor candidate for queue building
#[derive(Debug, Clone)]
pub struct VendorCandidate {
    pub store_id: Uuid,
    pub rating_score: Option<f64>,
    pub distance_km: Option<f64>,
    pub response_rate: Option<f64>,
}

/// Request to create a routing session
#[derive(Debug, Deserialize)]
pub struct CreateRoutingSessionRequest {
    pub customer_id: Uuid,
    pub channel_id: String,
    pub keyword_id: Option<i32>,
    pub category_id: Option<i32>,
    pub intent_type: String,
    pub request_description: String,
    pub urgency_level: String,
    pub is_one_time: bool,
    pub location_type: Option<String>,
    pub frequency_type: String,
    pub call_request_images: Option<Vec<String>>,
}

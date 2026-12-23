//! Direct Call models for PSTN fallback (Online-to-Offline calls).
//!
//! Represents calls between SIM cards and web clients via LiveKit + SIP trunks.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Call state enumeration
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallState {
    Idle,
    Ringing,
    Connected,
    Ended,
    Failed,
}

/// Call direction enumeration
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallDirection {
    /// SIM → Client (phone calls web user)
    Inbound,
    /// Client → SIM (web user initiates, phone rings)
    Outbound,
}

/// Represents a direct call between SIM and web client
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectCall {
    pub call_id: String,
    pub direction: CallDirection,
    pub room_name: String,
    pub sim_number: String,
    pub state: CallState,
    pub created_at: DateTime<Utc>,
    pub connected_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
    pub participants: Vec<String>,
    pub metadata: HashMap<String, serde_json::Value>,
}

impl DirectCall {
    /// Calculate call duration in seconds (if connected)
    pub fn duration_seconds(&self) -> Option<i64> {
        let connected = self.connected_at?;
        let end = self.ended_at.unwrap_or_else(Utc::now);
        Some((end - connected).num_seconds())
    }

    /// Convert to API response dict
    pub fn to_response(&self) -> DirectCallResponse {
        DirectCallResponse {
            call_id: self.call_id.clone(),
            direction: self.direction,
            room_name: self.room_name.clone(),
            sim_number: self.sim_number.clone(),
            state: self.state,
            created_at: self.created_at,
            connected_at: self.connected_at,
            ended_at: self.ended_at,
            participants: self.participants.clone(),
            duration_seconds: self.duration_seconds(),
            metadata: self.metadata.clone(),
        }
    }
}

/// API response shape for Direct Call
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DirectCallResponse {
    pub call_id: String,
    pub direction: CallDirection,
    pub room_name: String,
    pub sim_number: String,
    pub state: CallState,
    pub created_at: DateTime<Utc>,
    pub connected_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
    pub participants: Vec<String>,
    pub duration_seconds: Option<i64>,
    pub metadata: HashMap<String, serde_json::Value>,
}

/// Request to create an outbound call
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateDirectCallRequest {
    pub client_id: String,
    #[serde(default)]
    pub client_name: Option<String>,
    #[serde(default)]
    pub target_number: Option<String>,
    /// Which SIM to use: "sim1".."sim8", defaults to "sim1"
    #[serde(default)]
    pub preferred_sim: Option<String>,
}

/// Request to get room access token
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GetDirectCallTokenRequest {
    pub room_name: String,
    pub client_id: String,
    #[serde(default)]
    pub client_name: Option<String>,
}

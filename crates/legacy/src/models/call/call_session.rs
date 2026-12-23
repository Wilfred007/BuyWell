use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Serialize, Deserialize, Clone)]
pub struct CallSession {
    pub id: Uuid,
    pub call_id: String,
    pub started_at: Option<DateTime<Utc>>,
    pub ended_at: Option<DateTime<Utc>>,
    pub status: String,
    pub created_by: Option<Uuid>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CallParticipant {
    pub id: Uuid,
    pub call_session_id: Uuid,
    pub user_id: Uuid,
    pub joined_at: Option<DateTime<Utc>>,
    pub left_at: Option<DateTime<Utc>>,
    pub status: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CallHistory {
    pub id: Uuid,
    pub call_session_id: Uuid,
    pub duration_seconds: Option<i32>,
    pub participants_count: i32,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CreateCallSession {
    pub call_id: Option<String>, // If not provided, will be generated
}

#[derive(Debug, Serialize, Deserialize)]
pub struct UpdateCallSessionStatus {
    pub status: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct JoinCallRequest {
    pub call_id: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CallParticipantRedis {
    pub user_id: String,
    pub call_id: String,
    pub joined_at: i64, // Unix timestamp
    pub status: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct GetCallHistoryResponse {
    pub call_sessions: Vec<CallSessionWithDetails>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CallSessionWithDetails {
    pub call_session: CallSession,
    pub participants_count: i32,
    pub duration_seconds: Option<i32>,
}

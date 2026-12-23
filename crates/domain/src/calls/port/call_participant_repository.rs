//! Persistence port for live call-participant presence.

use chrono::{DateTime, Utc};
use kudicall_common::{CallParticipantId, UserId};

use crate::calls::CallParticipant;
use crate::error::DomainError;

/// Result of disconnecting one participant under the repository's lock.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeaveParticipantOutcome {
    /// The participant row, if it was connected before this operation.
    pub participant: Option<CallParticipant>,
    /// Connected presences remaining in the channel after the update.
    pub connected_remaining: u64,
}

/// Persists channel-scoped media presence independently of call lifecycle rows.
#[async_trait::async_trait]
pub trait CallParticipantRepository: Send + Sync {
    /// Connect or reconnect `user_id`, leaving at most one current row.
    async fn connect(
        &self,
        id: CallParticipantId,
        channel_id: &str,
        user_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<CallParticipant, DomainError>;

    /// Disconnect `user_id` and count remaining connected rows atomically.
    async fn disconnect(
        &self,
        channel_id: &str,
        user_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<LeaveParticipantOutcome, DomainError>;

    /// List connected participants in join order.
    async fn list_connected(&self, channel_id: &str) -> Result<Vec<CallParticipant>, DomainError>;
}

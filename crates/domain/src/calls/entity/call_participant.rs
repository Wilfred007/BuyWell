//! Live per-user presence in a call signaling channel.

use chrono::{DateTime, Utc};
use kudicall_common::{CallParticipantId, UserId};

/// Whether a user is currently connected to a call channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallParticipantStatus {
    /// The user's media client is connected.
    Connected,
    /// The user has left the media session.
    Disconnected,
}

/// One user's latest connection interval in a call channel.
///
/// There is one row per `(channel_id, user_id)`. Rejoining refreshes the
/// interval instead of accumulating stale connected rows; otherwise a crash
/// or reconnect could prevent the last-participant auto-end invariant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallParticipant {
    /// Stable participant-presence identifier.
    pub id: CallParticipantId,
    /// Signaling channel shared by every fan-out call row.
    pub channel_id: String,
    /// User whose presence this row represents.
    pub user_id: UserId,
    /// Beginning of the current or most recent connection interval.
    pub joined_at: DateTime<Utc>,
    /// End of the interval, absent while connected.
    pub left_at: Option<DateTime<Utc>>,
    /// Current presence state.
    pub status: CallParticipantStatus,
}

impl CallParticipant {
    /// Create a connected participant presence.
    pub fn connected(
        id: CallParticipantId,
        channel_id: String,
        user_id: UserId,
        joined_at: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            channel_id,
            user_id,
            joined_at,
            left_at: None,
            status: CallParticipantStatus::Connected,
        }
    }
}

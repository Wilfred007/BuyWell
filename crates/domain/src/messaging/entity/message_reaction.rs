//! A user's reaction to one message.

use chrono::{DateTime, Utc};
use kudicall_common::{MessageId, UserId};

use crate::messaging::Reaction;

#[derive(Debug, Clone, PartialEq, Eq)]
/// One idempotently stored reaction by a user on a message.
pub struct MessageReaction {
    /// Reacted-to message.
    pub message_id: MessageId,
    /// Reacting user.
    pub user_id: UserId,
    /// Bounded reaction value.
    pub reaction: Reaction,
    /// First creation time.
    pub created_at: DateTime<Utc>,
}

//! Monotonic read cursor for one conversation participant.

use chrono::{DateTime, Utc};
use kudicall_common::{ConversationId, MessageId, UserId};

#[derive(Debug, Clone, PartialEq, Eq)]
/// The furthest message durably read by one conversation participant.
pub struct ConversationReadState {
    /// Conversation whose cursor advanced.
    pub conversation_id: ConversationId,
    /// Participant owning the cursor.
    pub user_id: UserId,
    /// Furthest chronologically read message.
    pub last_read_message_id: MessageId,
    /// Time the cursor last advanced.
    pub read_at: DateTime<Utc>,
}

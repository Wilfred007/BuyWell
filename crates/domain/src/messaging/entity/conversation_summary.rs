//! [`ConversationSummary`]: a conversation as the chat list shows it, with
//! everything a list row needs so the client does not make a call per row.

use chrono::{DateTime, Utc};
use kudicall_common::{MessageId, StoreId, UserId};

use crate::messaging::entity::{Conversation, ReceiptStatus};
use crate::messaging::value_object::MessageKind;

/// The other person in a direct conversation, as much of them as a list row
/// shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationPerson {
    /// Their user id.
    pub id: UserId,
    /// Their profile first name, if set.
    pub first_name: Option<String>,
    /// Their profile last name, if set.
    pub last_name: Option<String>,
    /// Their profile image id, if set. An id, not a URL, like every other
    /// profile response.
    pub profile_image_id: Option<String>,
}

/// The newest message that has not been deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationLastMessage {
    /// The message's id.
    pub id: MessageId,
    /// Who sent it.
    pub sender_id: UserId,
    /// What kind of message it is. For anything but text the body is only a
    /// fallback description, so a client should switch on the kind.
    pub kind: MessageKind,
    /// The message text, or the fallback text for rich content. Not truncated
    /// here; the response shortens it.
    pub body: String,
    /// When it was sent.
    pub created_at: DateTime<Utc>,
    /// This message's own receipt status. An older message's receipt never
    /// affects it.
    pub status: ReceiptStatus,
}

/// The store a conversation is about, when it has one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationStoreContext {
    /// The store's id.
    pub id: StoreId,
    /// The store's current name.
    pub name: String,
    /// The store's owner.
    pub owner_user_id: UserId,
}

/// The most group members a chat-list row carries. A group can be large and the
/// list is not paginated, so the rest come from the conversation's own
/// participants endpoint.
pub const GROUP_PARTICIPANTS_IN_LIST: i64 = 20;

/// One row of a user's chat list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationSummary {
    /// The conversation itself.
    pub conversation: Conversation,
    /// How many people are in it.
    pub participant_count: u32,
    /// The other person, for a direct conversation. `None` for a group.
    pub other_participant: Option<ConversationPerson>,
    /// The people in a group conversation, earliest joined first, capped at
    /// [`GROUP_PARTICIPANTS_IN_LIST`]. Empty for a direct conversation, which
    /// has `other_participant` instead. `participant_count` is the real total.
    pub participants: Vec<ConversationPerson>,
    /// The newest undeleted message, `None` for an empty conversation (an
    /// imported legacy thread, whose old messages are not carried over).
    pub last_message: Option<ConversationLastMessage>,
    /// Messages from other people that the caller has not read yet.
    pub unread_count: u32,
    /// The store the conversation is with, if any.
    pub store: Option<ConversationStoreContext>,
    /// The store team member currently handling it, if it is assigned.
    pub assigned_to: Option<UserId>,
}

impl ConversationSummary {
    /// When the conversation last had activity: its newest message, else its
    /// creation. The list is ordered by this, newest first.
    pub fn last_activity_at(&self) -> DateTime<Utc> {
        self.last_message
            .as_ref()
            .map_or(self.conversation.created_at, |m| m.created_at)
    }
}

//! The [`Message`] entity.

use chrono::{DateTime, Utc};
use kudicall_common::{ConversationId, MessageId, UserId};

use crate::messaging::value_object::{MessageBody, MessageKind};

/// One entry in a conversation's chronological message stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    /// Unique identifier.
    pub id: MessageId,
    /// The conversation this message was sent into.
    pub conversation_id: ConversationId,
    /// The user who sent it.
    pub sender_id: UserId,
    /// The message's canonical content kind.
    pub kind: MessageKind,
    /// Text content or a safe legacy fallback for rich content.
    pub body: MessageBody,
    /// The message this row replies to, when applicable.
    pub reply_to_message_id: Option<MessageId>,
    /// The accessible source snapshotted by a forwarded row, when applicable.
    pub forwarded_from_message_id: Option<MessageId>,
    /// The most recent edit timestamp.
    pub edited_at: Option<DateTime<Utc>>,
    /// The soft-deletion timestamp. Retained content is never cleared.
    pub deleted_at: Option<DateTime<Utc>>,
    /// When the message was sent.
    pub created_at: DateTime<Utc>,
}

impl Message {
    /// Build a freshly sent message. `now` comes from the caller's injected
    /// `Clock`.
    pub fn new(
        id: MessageId,
        conversation_id: ConversationId,
        sender_id: UserId,
        body: MessageBody,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            conversation_id,
            sender_id,
            kind: MessageKind::Text,
            body,
            reply_to_message_id: None,
            forwarded_from_message_id: None,
            edited_at: None,
            deleted_at: None,
            created_at: now,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn message_kind_round_trips_all_wire_labels() {
        for kind in [
            MessageKind::Text,
            MessageKind::Audio,
            MessageKind::File,
            MessageKind::MoneyRequest,
            MessageKind::MoneySent,
        ] {
            assert_eq!(MessageKind::parse(kind.as_str()), Some(kind));
        }
    }

    #[test]
    fn new_text_has_no_rich_links_or_lifecycle_timestamps() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let message = Message::new(
            MessageId::generate(),
            ConversationId::generate(),
            UserId::generate(),
            MessageBody::parse("hello").unwrap(),
            now,
        );

        assert_eq!(message.kind, MessageKind::Text);
        assert_eq!(message.reply_to_message_id, None);
        assert_eq!(message.forwarded_from_message_id, None);
        assert_eq!(message.edited_at, None);
        assert_eq!(message.deleted_at, None);
    }

    #[test]
    fn new_builds_the_given_fields() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let id = MessageId::generate();
        let conversation_id = ConversationId::generate();
        let sender_id = UserId::generate();
        let body = MessageBody::parse("hello").unwrap();
        let m = Message::new(id, conversation_id, sender_id, body.clone(), now);
        assert_eq!(m.id, id);
        assert_eq!(m.conversation_id, conversation_id);
        assert_eq!(m.sender_id, sender_id);
        assert_eq!(m.body, body);
        assert_eq!(m.created_at, now);
    }
}

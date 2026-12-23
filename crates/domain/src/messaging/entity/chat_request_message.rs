//! The [`ChatRequestMessage`] entity: one message on a chat request, sent
//! before any vendor has accepted (and so before a real
//! [`crate::messaging::entity::Message`]/[`crate::messaging::entity::Conversation`]
//! pair exists). Mirrors legacy's `keyword_category_chat_request_messages`
//! table.

use chrono::{DateTime, Utc};
use kudicall_common::{ChatRequestId, ChatRequestMessageId};

use crate::error::DomainError;
use crate::messaging::value_object::MessageBody;

/// One pre-conversation message on a chat request.
#[derive(Debug, Clone, PartialEq)]
pub struct ChatRequestMessage {
    /// This message's identifier.
    pub id: ChatRequestMessageId,
    /// The request it belongs to.
    pub request_id: ChatRequestId,
    /// The message text.
    pub body: MessageBody,
    /// When it was sent.
    pub created_at: DateTime<Utc>,
}

impl ChatRequestMessage {
    /// Build a freshly sent message.
    ///
    /// # Errors
    /// `DomainError::InvalidMessageBody` if `text` is empty (after
    /// trimming) or too long — reuses
    /// [`crate::messaging::value_object::MessageBody`]'s own validation
    /// rather than a second copy of the same rule.
    pub fn new(
        id: ChatRequestMessageId,
        request_id: ChatRequestId,
        text: &str,
        now: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        Ok(Self {
            id,
            request_id,
            body: MessageBody::parse(text)?,
            created_at: now,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn now() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    #[test]
    fn new_builds_a_message() {
        let m = ChatRequestMessage::new(
            ChatRequestMessageId::generate(),
            ChatRequestId::generate(),
            "Do you have this in blue?",
            now(),
        )
        .unwrap();
        assert_eq!(m.body.as_str(), "Do you have this in blue?");
    }

    #[test]
    fn new_rejects_an_empty_body() {
        let err = ChatRequestMessage::new(
            ChatRequestMessageId::generate(),
            ChatRequestId::generate(),
            "   ",
            now(),
        )
        .unwrap_err();
        assert_eq!(err, DomainError::InvalidMessageBody);
    }
}

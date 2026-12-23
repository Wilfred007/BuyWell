//! Edit an eligible sender-owned text or reply within fifteen minutes.

use crate::error::UseCaseError;
use chrono::Duration;
use kudicall_common::{Clock, MessageId, UserId};
use kudicall_domain::messaging::{
    ConversationRepository, MessageBody, MessageDetail, MessageKind, MessageRepository,
};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::DomainError;
use std::sync::Arc;

#[derive(Debug)]
/// Input for editing a sender-owned message.
pub struct EditMessageCommand {
    /// Authenticated sender requesting the edit.
    pub actor_id: UserId,
    /// Message to edit.
    pub message_id: MessageId,
    /// Replacement text body.
    pub body: String,
}

/// Edits eligible text messages and notifies conversation participants.
pub struct EditMessage {
    messages: Arc<dyn MessageRepository>,
    conversations: Arc<dyn ConversationRepository>,
    clock: Arc<dyn Clock>,
    realtime: Arc<dyn RealtimePublisher>,
}

impl EditMessage {
    /// Creates an edit-message use case.
    pub fn new(
        messages: Arc<dyn MessageRepository>,
        conversations: Arc<dyn ConversationRepository>,
        clock: Arc<dyn Clock>,
        realtime: Arc<dyn RealtimePublisher>,
    ) -> Self {
        Self {
            messages,
            conversations,
            clock,
            realtime,
        }
    }
    /// Replaces the message body when the actor owns an eligible message.
    pub async fn execute(
        &self,
        command: EditMessageCommand,
    ) -> Result<MessageDetail, UseCaseError> {
        let current = self
            .messages
            .find_visible(command.message_id, command.actor_id)
            .await?
            .ok_or(DomainError::MessageNotFound)?;
        if current.message.sender_id != command.actor_id {
            return Err(DomainError::MessageNotFound.into());
        }
        if current.message.kind != MessageKind::Text
            || current.message.forwarded_from_message_id.is_some()
        {
            return Err(DomainError::InvalidMessageKind.into());
        }
        let now = self.clock.now();
        if now.signed_duration_since(current.message.created_at) > Duration::minutes(15) {
            return Err(DomainError::MessageEditWindowExpired.into());
        }
        let edited = self
            .messages
            .edit_text(
                command.message_id,
                command.actor_id,
                MessageBody::parse(&command.body)?,
                now,
            )
            .await?;
        if let Ok(participants) = self
            .conversations
            .list_participants(edited.message.conversation_id)
            .await
        {
            for participant in participants {
                if let Err(error) = self
                    .realtime
                    .publish(
                        participant.user_id,
                        RealtimeEvent::MessageEdited {
                            conversation_id: edited.message.conversation_id,
                            message_id: edited.message.id,
                            edited_at: now,
                        },
                    )
                    .await
                {
                    tracing::warn!("failed to publish MessageEdited: {error}");
                }
            }
        }
        Ok(edited)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::messaging::testing::{
        FakeConversationRepository, FakeMessageRepository, FakeRealtimePublisher, SharedStore,
        Store,
    };
    use chrono::{TimeZone, Utc};
    use kudicall_common::{ConversationId, TestClock};
    use kudicall_domain::messaging::{ConversationParticipant, Message};
    use std::sync::Mutex;

    fn sent_at() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    async fn edit_at(elapsed: Duration) -> Result<MessageDetail, UseCaseError> {
        let conversation_id = ConversationId::generate();
        let actor_id = UserId::generate();
        let message_id = MessageId::generate();
        let store: SharedStore = Arc::new(Mutex::new(Store {
            participants: vec![ConversationParticipant::new(
                conversation_id,
                actor_id,
                sent_at(),
            )],
            messages: vec![Message::new(
                message_id,
                conversation_id,
                actor_id,
                MessageBody::parse("before").unwrap(),
                sent_at(),
            )],
            ..Default::default()
        }));
        let use_case = EditMessage::new(
            Arc::new(FakeMessageRepository {
                store: store.clone(),
            }),
            Arc::new(FakeConversationRepository { store }),
            Arc::new(TestClock::new(sent_at() + elapsed)),
            Arc::new(FakeRealtimePublisher::default()),
        );

        use_case
            .execute(EditMessageCommand {
                actor_id,
                message_id,
                body: "after".to_owned(),
            })
            .await
    }

    #[tokio::test]
    async fn edit_at_fourteen_minutes_fifty_nine_seconds_is_allowed() {
        let edited = edit_at(Duration::minutes(14) + Duration::seconds(59))
            .await
            .unwrap();
        assert_eq!(edited.message.body.as_str(), "after");
    }

    #[tokio::test]
    async fn edit_at_exactly_fifteen_minutes_is_allowed() {
        let edited = edit_at(Duration::minutes(15)).await.unwrap();
        assert_eq!(edited.message.body.as_str(), "after");
    }

    #[tokio::test]
    async fn edit_after_fifteen_minutes_is_rejected() {
        let error = edit_at(Duration::minutes(15) + Duration::seconds(1))
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            UseCaseError::Domain(DomainError::MessageEditWindowExpired)
        ));
    }
}

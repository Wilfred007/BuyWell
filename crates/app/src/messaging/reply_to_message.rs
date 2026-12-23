//! Reply to a visible message in the same conversation.

use std::sync::Arc;

use kudicall_common::{Clock, ConversationId, MessageId, UserId};
use kudicall_domain::messaging::{
    ConversationRepository, Message, MessageBody, MessageDetail, MessageRepository,
};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

#[derive(Debug)]
/// Input for a text reply to an existing visible message.
pub struct ReplyToMessageCommand {
    /// Authenticated sender.
    pub actor_id: UserId,
    /// Conversation receiving the reply.
    pub conversation_id: ConversationId,
    /// Visible source message in the same conversation.
    pub source_message_id: MessageId,
    /// Reply text.
    pub body: String,
}

/// Creates a text reply in the source message's conversation.
pub struct ReplyToMessage {
    conversations: Arc<dyn ConversationRepository>,
    messages: Arc<dyn MessageRepository>,
    clock: Arc<dyn Clock>,
    realtime: Arc<dyn RealtimePublisher>,
}

impl ReplyToMessage {
    /// Builds the use case over its repositories, clock, and publisher.
    pub fn new(
        conversations: Arc<dyn ConversationRepository>,
        messages: Arc<dyn MessageRepository>,
        clock: Arc<dyn Clock>,
        realtime: Arc<dyn RealtimePublisher>,
    ) -> Self {
        Self {
            conversations,
            messages,
            clock,
            realtime,
        }
    }

    /// Validates and persists a reply, then publishes best-effort realtime events.
    pub async fn execute(&self, cmd: ReplyToMessageCommand) -> Result<MessageDetail, UseCaseError> {
        if !self
            .conversations
            .is_participant(cmd.conversation_id, cmd.actor_id)
            .await?
        {
            return Err(DomainError::ConversationNotFound.into());
        }
        let source = self
            .messages
            .find_visible(cmd.source_message_id, cmd.actor_id)
            .await?
            .ok_or(DomainError::MessageNotFound)?;
        if source.message.conversation_id != cmd.conversation_id {
            return Err(DomainError::InvalidMessageRelation.into());
        }
        if source.message.deleted_at.is_some() {
            return Err(DomainError::MessageDeleted.into());
        }

        let mut message = Message::new(
            MessageId::generate(),
            cmd.conversation_id,
            cmd.actor_id,
            MessageBody::parse(&cmd.body)?,
            self.clock.now(),
        );
        message.reply_to_message_id = Some(source.message.id);
        self.messages.append(&message).await?;

        publish_message(
            &*self.conversations,
            &*self.realtime,
            &message,
            cmd.actor_id,
        )
        .await;
        Ok(MessageDetail {
            message,
            attachment: None,
            media: None,
            payment_request: None,
            money_sent: None,
            product_card: None,
            receipt: None,
        })
    }
}

async fn publish_message(
    conversations: &dyn ConversationRepository,
    realtime: &dyn RealtimePublisher,
    message: &Message,
    sender_id: UserId,
) {
    if let Ok(participants) = conversations
        .list_participants(message.conversation_id)
        .await
    {
        for participant in participants {
            if let Err(error) = realtime
                .publish(
                    participant.user_id,
                    RealtimeEvent::MessageSent {
                        conversation_id: message.conversation_id,
                        message_id: message.id,
                        sender_id,
                    },
                )
                .await
            {
                tracing::warn!("failed to publish MessageSent event: {error}");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::messaging::testing::{
        FakeConversationRepository, FakeMessageRepository, FakeRealtimePublisher, Store,
    };
    use chrono::{TimeZone, Utc};
    use kudicall_common::TestClock;
    use kudicall_domain::messaging::{
        ConversationParticipant, ConversationRepository, MessageRepository,
    };
    use std::sync::Mutex;

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    #[tokio::test]
    async fn cross_conversation_and_hidden_sources_are_rejected() {
        let actor = UserId::generate();
        let destination = ConversationId::generate();
        let other = ConversationId::generate();
        let hidden = ConversationId::generate();
        let other_message = Message::new(
            MessageId::generate(),
            other,
            actor,
            MessageBody::parse("source").unwrap(),
            now(),
        );
        let hidden_message = Message::new(
            MessageId::generate(),
            hidden,
            UserId::generate(),
            MessageBody::parse("hidden").unwrap(),
            now(),
        );
        let store = Arc::new(Mutex::new(Store {
            participants: vec![
                ConversationParticipant::new(destination, actor, now()),
                ConversationParticipant::new(other, actor, now()),
            ],
            messages: vec![other_message.clone(), hidden_message.clone()],
            ..Default::default()
        }));
        let use_case = ReplyToMessage::new(
            Arc::new(FakeConversationRepository {
                store: store.clone(),
            }) as Arc<dyn ConversationRepository>,
            Arc::new(FakeMessageRepository {
                store: store.clone(),
            }) as Arc<dyn MessageRepository>,
            Arc::new(TestClock::new(now())),
            Arc::new(FakeRealtimePublisher::default()),
        );
        let cross = use_case
            .execute(ReplyToMessageCommand {
                actor_id: actor,
                conversation_id: destination,
                source_message_id: other_message.id,
                body: "reply".to_string(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            cross,
            UseCaseError::Domain(DomainError::InvalidMessageRelation)
        ));
        let hidden = use_case
            .execute(ReplyToMessageCommand {
                actor_id: actor,
                conversation_id: destination,
                source_message_id: hidden_message.id,
                body: "reply".to_string(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            hidden,
            UseCaseError::Domain(DomainError::MessageNotFound)
        ));
        assert_eq!(store.lock().unwrap().messages.len(), 2);
    }
}

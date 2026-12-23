//! Forward a visible message to one or more accessible conversations.

use std::collections::HashSet;
use std::sync::Arc;

use kudicall_common::{Clock, ConversationId, MessageId, UserId};
use kudicall_domain::messaging::{
    ConversationRepository, Message, MessageDetail, MessageKind, MessageRepository,
};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

#[derive(Debug)]
/// Input for forwarding one visible message to up to ten conversations.
pub struct ForwardMessageCommand {
    /// Authenticated forwarding user.
    pub actor_id: UserId,
    /// Visible source message.
    pub source_message_id: MessageId,
    /// Unique destination conversations accessible to the actor.
    pub destination_conversation_ids: Vec<ConversationId>,
}

/// Copies a visible message into accessible destination timelines.
pub struct ForwardMessage {
    conversations: Arc<dyn ConversationRepository>,
    messages: Arc<dyn MessageRepository>,
    clock: Arc<dyn Clock>,
    realtime: Arc<dyn RealtimePublisher>,
}

impl ForwardMessage {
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

    /// Validates every destination before appending any forwarded row.
    pub async fn execute(
        &self,
        cmd: ForwardMessageCommand,
    ) -> Result<Vec<MessageDetail>, UseCaseError> {
        if cmd.destination_conversation_ids.is_empty()
            || cmd.destination_conversation_ids.len() > 10
            || cmd
                .destination_conversation_ids
                .iter()
                .collect::<HashSet<_>>()
                .len()
                != cmd.destination_conversation_ids.len()
        {
            return Err(DomainError::InvalidMessageRelation.into());
        }
        let source = self
            .messages
            .find_visible(cmd.source_message_id, cmd.actor_id)
            .await?
            .ok_or(DomainError::MessageNotFound)?;
        if source.message.deleted_at.is_some() {
            return Err(DomainError::MessageDeleted.into());
        }
        if matches!(
            source.message.kind,
            MessageKind::MoneyRequest
                | MessageKind::MoneySent
                | MessageKind::SharedProduct
                | MessageKind::CartProduct
        ) {
            return Err(DomainError::InvalidMessageKind.into());
        }
        for destination in &cmd.destination_conversation_ids {
            if !self
                .conversations
                .is_participant(*destination, cmd.actor_id)
                .await?
            {
                return Err(DomainError::ConversationNotFound.into());
            }
        }

        let mut forwarded = Vec::with_capacity(cmd.destination_conversation_ids.len());
        let mut batch = Vec::with_capacity(cmd.destination_conversation_ids.len());
        for destination in cmd.destination_conversation_ids {
            let mut message = source.message.clone();
            message.id = MessageId::generate();
            message.conversation_id = destination;
            message.sender_id = cmd.actor_id;
            message.reply_to_message_id = None;
            message.forwarded_from_message_id = Some(source.message.id);
            message.edited_at = None;
            message.deleted_at = None;
            message.created_at = self.clock.now();

            let attachment = source.attachment.as_ref().map(|source_attachment| {
                let mut attachment = source_attachment.clone();
                attachment.message_id = message.id;
                attachment
            });
            forwarded.push(MessageDetail {
                message: message.clone(),
                attachment: attachment.clone(),
                media: source.media.clone(),
                payment_request: None,
                money_sent: None,
                product_card: None,
                receipt: None,
            });
            batch.push((message, attachment));
        }
        self.messages.append_batch(&batch).await?;
        for detail in &forwarded {
            publish_message(
                &*self.conversations,
                &*self.realtime,
                &detail.message,
                cmd.actor_id,
            )
            .await;
        }
        Ok(forwarded)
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
        ConversationParticipant, ConversationRepository, MessageBody, MessageRepository,
    };
    use std::sync::Mutex;

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn build() -> (
        ForwardMessage,
        Arc<Mutex<Store>>,
        UserId,
        MessageId,
        ConversationId,
    ) {
        let actor = UserId::generate();
        let source_conversation = ConversationId::generate();
        let good_destination = ConversationId::generate();
        let source = Message::new(
            MessageId::generate(),
            source_conversation,
            actor,
            MessageBody::parse("source").unwrap(),
            now(),
        );
        let store = Arc::new(Mutex::new(Store {
            participants: vec![
                ConversationParticipant::new(source_conversation, actor, now()),
                ConversationParticipant::new(good_destination, actor, now()),
            ],
            messages: vec![source.clone()],
            ..Default::default()
        }));
        let use_case = ForwardMessage::new(
            Arc::new(FakeConversationRepository {
                store: store.clone(),
            }) as Arc<dyn ConversationRepository>,
            Arc::new(FakeMessageRepository {
                store: store.clone(),
            }) as Arc<dyn MessageRepository>,
            Arc::new(TestClock::new(now())),
            Arc::new(FakeRealtimePublisher::default()),
        );
        (use_case, store, actor, source.id, good_destination)
    }

    #[tokio::test]
    async fn one_inaccessible_destination_appends_nothing() {
        let (use_case, store, actor, source_message_id, good) = build();
        let error = use_case
            .execute(ForwardMessageCommand {
                actor_id: actor,
                source_message_id,
                destination_conversation_ids: vec![good, ConversationId::generate()],
            })
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            UseCaseError::Domain(DomainError::ConversationNotFound)
        ));
        assert_eq!(store.lock().unwrap().messages.len(), 1);
    }

    #[tokio::test]
    async fn eleven_destinations_are_rejected_before_appending() {
        let (use_case, store, actor, source_message_id, _) = build();
        let error = use_case
            .execute(ForwardMessageCommand {
                actor_id: actor,
                source_message_id,
                destination_conversation_ids: (0..11).map(|_| ConversationId::generate()).collect(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            UseCaseError::Domain(DomainError::InvalidMessageRelation)
        ));
        assert_eq!(store.lock().unwrap().messages.len(), 1);
    }

    #[tokio::test]
    async fn money_requests_are_not_forwarded_without_their_canonical_relation() {
        let (use_case, store, actor, source_message_id, destination) = build();
        store.lock().unwrap().messages[0].kind = MessageKind::MoneyRequest;

        let error = use_case
            .execute(ForwardMessageCommand {
                actor_id: actor,
                source_message_id,
                destination_conversation_ids: vec![destination],
            })
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            UseCaseError::Domain(DomainError::InvalidMessageKind)
        ));
        assert_eq!(store.lock().unwrap().messages.len(), 1);
    }
}

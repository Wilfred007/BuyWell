//! Publish ephemeral typing state to the other conversation participants.

use crate::error::UseCaseError;
use kudicall_common::{ConversationId, UserId};
use kudicall_domain::messaging::ConversationRepository;
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::DomainError;
use std::sync::Arc;

#[derive(Debug)]
/// Actor-scoped ephemeral typing input.
pub struct PublishTypingCommand {
    /// Authenticated participant.
    pub actor_id: UserId,
    /// Conversation receiving the event.
    pub conversation_id: ConversationId,
    /// Whether typing started or stopped.
    pub is_typing: bool,
}

/// Publishes typing state to every other current participant.
pub struct PublishTyping {
    conversations: Arc<dyn ConversationRepository>,
    realtime: Arc<dyn RealtimePublisher>,
}

impl PublishTyping {
    /// Builds the use case.
    pub fn new(
        conversations: Arc<dyn ConversationRepository>,
        realtime: Arc<dyn RealtimePublisher>,
    ) -> Self {
        Self {
            conversations,
            realtime,
        }
    }
    /// Authorizes and publishes the ephemeral state.
    pub async fn execute(&self, command: PublishTypingCommand) -> Result<(), UseCaseError> {
        if !self
            .conversations
            .is_participant(command.conversation_id, command.actor_id)
            .await?
        {
            return Err(DomainError::ConversationNotFound.into());
        }
        for participant in self
            .conversations
            .list_participants(command.conversation_id)
            .await?
        {
            if participant.user_id != command.actor_id {
                if let Err(error) = self
                    .realtime
                    .publish(
                        participant.user_id,
                        RealtimeEvent::TypingChanged {
                            conversation_id: command.conversation_id,
                            user_id: command.actor_id,
                            is_typing: command.is_typing,
                        },
                    )
                    .await
                {
                    tracing::warn!("failed to publish TypingChanged: {error}");
                }
            }
        }
        Ok(())
    }
}

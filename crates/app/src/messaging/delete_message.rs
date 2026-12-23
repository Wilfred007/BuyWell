//! Soft-delete a sender-owned message while retaining its audit content.

use crate::error::UseCaseError;
use kudicall_common::{Clock, MessageId, UserId};
use kudicall_domain::messaging::{ConversationRepository, MessageRepository};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::DomainError;
use std::sync::Arc;

#[derive(Debug)]
/// Input for deleting a sender-owned message.
pub struct DeleteMessageCommand {
    /// Authenticated sender requesting deletion.
    pub actor_id: UserId,
    /// Message to soft-delete.
    pub message_id: MessageId,
}

/// Soft-deletes sender-owned messages and notifies conversation participants.
pub struct DeleteMessage {
    messages: Arc<dyn MessageRepository>,
    conversations: Arc<dyn ConversationRepository>,
    clock: Arc<dyn Clock>,
    realtime: Arc<dyn RealtimePublisher>,
}

impl DeleteMessage {
    /// Creates a delete-message use case.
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
    /// Soft-deletes a message while retaining its stored audit content.
    pub async fn execute(&self, command: DeleteMessageCommand) -> Result<(), UseCaseError> {
        let current = self
            .messages
            .find_visible(command.message_id, command.actor_id)
            .await?
            .ok_or(DomainError::MessageNotFound)?;
        if current.message.sender_id != command.actor_id {
            return Err(DomainError::MessageNotFound.into());
        }
        let deleted_at = current
            .message
            .deleted_at
            .unwrap_or_else(|| self.clock.now());
        self.messages
            .soft_delete(command.message_id, command.actor_id, deleted_at)
            .await?;
        if let Ok(participants) = self
            .conversations
            .list_participants(current.message.conversation_id)
            .await
        {
            for participant in participants {
                if let Err(error) = self
                    .realtime
                    .publish(
                        participant.user_id,
                        RealtimeEvent::MessageDeleted {
                            conversation_id: current.message.conversation_id,
                            message_id: current.message.id,
                            deleted_at,
                        },
                    )
                    .await
                {
                    tracing::warn!("failed to publish MessageDeleted: {error}");
                }
            }
        }
        Ok(())
    }
}

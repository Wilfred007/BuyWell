//! Add or remove an idempotent reaction on an actor-visible message.

use std::sync::Arc;

use kudicall_common::{Clock, MessageId, UserId};
use kudicall_domain::messaging::{
    ConversationRepository, MessageEngagementRepository, MessageReaction, MessageRepository,
    Reaction,
};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

#[derive(Debug)]
/// Idempotent reaction mutation.
pub enum ReactionChange {
    /// Add a reaction.
    Add(Reaction),
    /// Remove a reaction.
    Remove(Reaction),
}

#[derive(Debug)]
/// Actor-scoped reaction input.
pub struct ChangeReactionCommand {
    /// Authenticated participant.
    pub actor_id: UserId,
    /// Actor-visible message.
    pub message_id: MessageId,
    /// Requested mutation.
    pub change: ReactionChange,
}

/// Changes a reaction and publishes only after persistence succeeds.
pub struct ChangeReaction {
    conversations: Arc<dyn ConversationRepository>,
    messages: Arc<dyn MessageRepository>,
    engagement: Arc<dyn MessageEngagementRepository>,
    clock: Arc<dyn Clock>,
    realtime: Arc<dyn RealtimePublisher>,
}

impl ChangeReaction {
    /// Builds the use case.
    pub fn new(
        conversations: Arc<dyn ConversationRepository>,
        messages: Arc<dyn MessageRepository>,
        engagement: Arc<dyn MessageEngagementRepository>,
        clock: Arc<dyn Clock>,
        realtime: Arc<dyn RealtimePublisher>,
    ) -> Self {
        Self {
            conversations,
            messages,
            engagement,
            clock,
            realtime,
        }
    }

    /// Applies an idempotent reaction mutation.
    pub async fn execute(&self, command: ChangeReactionCommand) -> Result<(), UseCaseError> {
        let detail = self
            .messages
            .find_visible(command.message_id, command.actor_id)
            .await?
            .ok_or(DomainError::MessageNotFound)?;
        if detail.message.deleted_at.is_some() {
            return Err(DomainError::MessageDeleted.into());
        }
        let event = match command.change {
            ReactionChange::Add(reaction) => {
                self.engagement
                    .add_reaction(&MessageReaction {
                        message_id: command.message_id,
                        user_id: command.actor_id,
                        reaction: reaction.clone(),
                        created_at: self.clock.now(),
                    })
                    .await?;
                let event = RealtimeEvent::ReactionAdded {
                    message_id: command.message_id,
                    user_id: command.actor_id,
                    reaction: reaction.as_str().to_string(),
                };
                event
            }
            ReactionChange::Remove(reaction) => {
                self.engagement
                    .remove_reaction(command.message_id, command.actor_id, &reaction)
                    .await?;
                let event = RealtimeEvent::ReactionRemoved {
                    message_id: command.message_id,
                    user_id: command.actor_id,
                    reaction: reaction.as_str().to_string(),
                };
                event
            }
        };
        if let Ok(participants) = self
            .conversations
            .list_participants(detail.message.conversation_id)
            .await
        {
            for participant in participants {
                if let Err(error) = self
                    .realtime
                    .publish(participant.user_id, event.clone())
                    .await
                {
                    tracing::warn!("failed to publish reaction change: {error}");
                }
            }
        }
        Ok(())
    }
}

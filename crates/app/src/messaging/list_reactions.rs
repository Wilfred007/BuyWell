//! List reactions for an actor-visible message.

use crate::error::UseCaseError;
use kudicall_common::{MessageId, UserId};
use kudicall_domain::messaging::{MessageEngagementRepository, MessageReaction, MessageRepository};
use kudicall_domain::DomainError;
use std::sync::Arc;

/// Lists reactions after actor-scoped message authorization.
pub struct ListReactions {
    messages: Arc<dyn MessageRepository>,
    engagement: Arc<dyn MessageEngagementRepository>,
}

impl ListReactions {
    /// Builds the use case.
    pub fn new(
        messages: Arc<dyn MessageRepository>,
        engagement: Arc<dyn MessageEngagementRepository>,
    ) -> Self {
        Self {
            messages,
            engagement,
        }
    }
    /// Returns reactions for a visible message.
    pub async fn execute(
        &self,
        actor_id: UserId,
        message_id: MessageId,
    ) -> Result<Vec<MessageReaction>, UseCaseError> {
        self.messages
            .find_visible(message_id, actor_id)
            .await?
            .ok_or(DomainError::MessageNotFound)?;
        Ok(self.engagement.list_reactions(message_id).await?)
    }
}

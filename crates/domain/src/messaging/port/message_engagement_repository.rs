//! Persistence contract for durable chat engagement state.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{ConversationId, MessageId, UserId};

use crate::error::DomainError;
use crate::messaging::port::receipt_repository::NewDelivery;
use crate::messaging::{ConversationReadState, MessageReaction, Reaction};

/// Outcome of advancing a read cursor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadAdvance {
    /// The cursor after the call (unchanged if it could not move forward).
    pub state: ConversationReadState,
    /// Incoming messages whose read receipt this call created or completed,
    /// with their senders. Empty when the cursor did not advance, so a retry
    /// never re-notifies.
    pub newly_read: Vec<NewDelivery>,
}

#[async_trait]
/// Durable read-cursor and reaction persistence.
pub trait MessageEngagementRepository: Send + Sync {
    /// Advances a user's cursor without ever allowing chronological regression.
    ///
    /// In the same transaction, marks the incoming messages between the old
    /// cursor (exclusive) and `through` (inclusive) as read, establishing
    /// delivery at the same instant if no delivery receipt exists yet. Messages
    /// at or before the old cursor get no new timestamps.
    async fn advance_read(
        &self,
        conversation_id: ConversationId,
        user_id: UserId,
        through: MessageId,
        at: DateTime<Utc>,
    ) -> Result<ReadAdvance, DomainError>;

    /// Loads a participant's current read cursor.
    async fn read_state(
        &self,
        conversation_id: ConversationId,
        user_id: UserId,
    ) -> Result<Option<ConversationReadState>, DomainError>;

    /// Adds a reaction idempotently.
    async fn add_reaction(&self, reaction: &MessageReaction) -> Result<(), DomainError>;

    /// Removes a reaction idempotently.
    async fn remove_reaction(
        &self,
        message_id: MessageId,
        user_id: UserId,
        reaction: &Reaction,
    ) -> Result<(), DomainError>;

    /// Lists reactions for a message.
    async fn list_reactions(
        &self,
        message_id: MessageId,
    ) -> Result<Vec<MessageReaction>, DomainError>;
}

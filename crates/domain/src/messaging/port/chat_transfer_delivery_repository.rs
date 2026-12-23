//! Atomic delivery of committed wallet transfers into chat timelines.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{ConversationId, LedgerTransactionId, Money, OutboxMessageId, UserId};

use crate::error::DomainError;
use crate::messaging::Message;

/// The durable instruction written beside a committed ledger transfer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatTransferPayload {
    /// Conversation receiving the money-sent message.
    pub conversation_id: ConversationId,
    /// User whose wallet was debited.
    pub sender_id: UserId,
    /// User whose wallet was credited.
    pub recipient_id: UserId,
    /// Posted ledger transaction proving the movement.
    pub transaction_id: LedgerTransactionId,
    /// Amount moved.
    pub amount: Money,
    /// Optional chat context.
    pub note: Option<String>,
}

/// Persists one money-sent message and consumes its outbox instruction atomically.
#[async_trait]
pub trait ChatTransferDeliveryRepository: Send + Sync {
    /// Returns the existing message on an at-least-once replay.
    async fn deliver(
        &self,
        outbox_id: OutboxMessageId,
        payload: &ChatTransferPayload,
        at: DateTime<Utc>,
    ) -> Result<Message, DomainError>;
}

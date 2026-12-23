//! The [`ReceiptRepository`] port: durable recipient delivery receipts.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{ConversationId, MessageId, UserId};

use crate::error::DomainError;

/// A message that a receipt write newly affected, with the account that must
/// be told about it (the message's sender).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NewDelivery {
    /// The message whose receipt changed.
    pub message_id: MessageId,
    /// Who sent it, and therefore who is notified.
    pub sender_id: UserId,
}

/// Result of a delivery acknowledgement.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryOutcome {
    /// Every id in the request, including ones that were already acknowledged.
    /// This is what a client may treat as committed.
    pub accepted: Vec<MessageId>,
    /// Only the messages whose receipt row was created by this call. Replays
    /// and duplicates are absent, so they never produce a second notification.
    pub newly_delivered: Vec<NewDelivery>,
    /// The persisted delivery time used for `newly_delivered`.
    pub delivered_at: DateTime<Utc>,
}

/// Persistence for delivery receipts.
#[async_trait]
pub trait ReceiptRepository: Send + Sync {
    /// Records that `recipient_id` received `message_ids`.
    ///
    /// Validates, in one transaction, that every id belongs to
    /// `conversation_id` and was not sent by `recipient_id`, then inserts
    /// receipts idempotently: an existing receipt keeps its first timestamp.
    ///
    /// # Errors
    ///
    /// [`DomainError::ReceiptRejected`] if `message_ids` is empty, any id is
    /// not in the conversation, or any message was sent by the recipient.
    /// Nothing is written in that case.
    async fn acknowledge_delivery(
        &self,
        conversation_id: ConversationId,
        recipient_id: UserId,
        message_ids: &[MessageId],
        at: DateTime<Utc>,
    ) -> Result<DeliveryOutcome, DomainError>;
}

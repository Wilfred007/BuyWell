//! The [`MessageRepository`] port.

use async_trait::async_trait;
use kudicall_common::{
    ConversationId, LedgerTransactionId, MessageId, Money, PaymentRequestId, UserId,
};

use crate::error::DomainError;
use crate::messaging::entity::{Message, MessageAttachment};
use crate::wallet::entity::PaymentRequestStatus;

/// A timeline message together with its optional canonical media relation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageDetail {
    /// The chronological message envelope.
    pub message: Message,
    /// Canonical attachment metadata for audio and file messages.
    pub attachment: Option<MessageAttachment>,
    /// Ready delivery metadata joined from the canonical media row.
    pub media: Option<MessageMediaDetail>,
    /// Canonical request metadata for a `money_request` timeline row.
    pub payment_request: Option<PaymentRequestMessageDetail>,
    /// Canonical ledger-backed transfer metadata for a `money_sent` row.
    pub money_sent: Option<MoneySentMessageDetail>,
    /// Retained catalog or cart snapshot, independent of current catalog state.
    pub product_card: Option<super::product_card_repository::ProductCardDetail>,
    /// The receiving account's delivery/read receipt in a direct or store
    /// conversation; `None` until the recipient confirms (and always in groups).
    pub receipt: Option<crate::messaging::entity::MessageReceipt>,
}

/// Public projection of the pending payment request linked to a chat message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentRequestMessageDetail {
    /// Stable request identity.
    pub id: PaymentRequestId,
    /// Requested amount and currency.
    pub amount: Money,
    /// Current request lifecycle state.
    pub status: PaymentRequestStatus,
    /// Optional requester-supplied context.
    pub note: Option<String>,
}

/// Public projection of a ledger-backed transfer linked to a chat message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MoneySentMessageDetail {
    /// Posted ledger transaction proving the transfer.
    pub transaction_id: LedgerTransactionId,
    /// Amount transferred.
    pub amount: Money,
    /// Optional sender-supplied context.
    pub note: Option<String>,
}

/// Public delivery metadata for a message attachment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageMediaDetail {
    /// Confirmed public delivery URL.
    pub url: String,
    /// Canonical MIME type captured when the media object was created.
    pub mime_type: String,
}

/// Persistence for messages.
#[async_trait]
pub trait MessageRepository: Send + Sync {
    /// Appends a single message.
    async fn append(&self, message: &Message) -> Result<(), DomainError>;

    /// Atomically appends a message and its canonical media attachment.
    async fn append_with_attachment(
        &self,
        message: &Message,
        attachment: &MessageAttachment,
    ) -> Result<(), DomainError>;

    /// Atomically appends every message and optional attachment, or none.
    async fn append_batch(
        &self,
        messages: &[(Message, Option<MessageAttachment>)],
    ) -> Result<(), DomainError>;

    /// Finds a message only when `actor_id` participates in its conversation.
    async fn find_visible(
        &self,
        message_id: MessageId,
        actor_id: UserId,
    ) -> Result<Option<MessageDetail>, DomainError>;

    /// Newest-first keyset page (`ORDER BY created_at DESC, id DESC`).
    /// `before` is the id of the last message of the previous page; the
    /// infra implementation resolves its `(created_at, id)` internally via
    /// a join/subquery, so callers only ever pass a plain id, never a
    /// timestamp. `None` for the first page. `limit` is already clamped by
    /// the caller (the app-layer use case) to a sane maximum.
    async fn list_for_conversation(
        &self,
        conversation_id: ConversationId,
        before: Option<MessageId>,
        limit: u32,
    ) -> Result<Vec<MessageDetail>, DomainError>;

    /// Atomically retains the previous text before replacing it.
    async fn edit_text(
        &self,
        message_id: MessageId,
        actor_id: UserId,
        replacement: crate::messaging::MessageBody,
        edited_at: chrono::DateTime<chrono::Utc>,
    ) -> Result<MessageDetail, DomainError>;

    /// Soft-deletes a sender-owned message idempotently.
    async fn soft_delete(
        &self,
        message_id: MessageId,
        actor_id: UserId,
        deleted_at: chrono::DateTime<chrono::Utc>,
    ) -> Result<(), DomainError>;
}

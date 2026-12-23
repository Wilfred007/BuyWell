//! Atomic persistence contract for chat payment requests.

use async_trait::async_trait;
use kudicall_common::IdempotencyKey;

use crate::error::DomainError;
use crate::messaging::Message;
use crate::wallet::entity::PaymentRequest;
use crate::wallet::port::RequestFingerprint;

/// Stable result of a committed request and timeline row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestMoneyReceipt {
    /// Pending payment request.
    pub request: PaymentRequest,
    /// Linked `money_request` timeline message.
    pub message: Message,
    /// Optional normalized human note.
    pub note: Option<String>,
}

/// Result of claiming an idempotency key and creating the linked rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RequestMoneyOutcome {
    /// This call created and committed the rows.
    Created(RequestMoneyReceipt),
    /// A previous identical call committed; return its stable identities.
    Replayed(RequestMoneyReceipt),
    /// The key already belongs to a different request.
    Conflict,
}

/// Writes a pending payment request and its timeline representation atomically.
#[async_trait]
pub trait ChatMoneyRepository: Send + Sync {
    /// Creates or replays the request without changing any wallet balance.
    async fn create_request(
        &self,
        request: &PaymentRequest,
        message: &Message,
        note: Option<&str>,
        idempotency_key: IdempotencyKey,
        fingerprint: &RequestFingerprint,
    ) -> Result<RequestMoneyOutcome, DomainError>;
}

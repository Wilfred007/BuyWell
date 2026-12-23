//! Persistence contract for mutually engaged store broadcasts.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{ConversationId, IdempotencyKey, MessageId, StoreId, UserId};

use crate::error::DomainError;
use crate::messaging::MessageBody;
use crate::wallet::port::RequestFingerprint;

/// One customer and their existing private store conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BroadcastRecipient {
    /// Eligible customer.
    pub user_id: UserId,
    /// Existing store-scoped conversation used for private delivery.
    pub conversation_id: ConversationId,
}

/// One private message in a broadcast batch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BroadcastDelivery {
    /// Customer receiving this message.
    pub recipient_id: UserId,
    /// Existing private store conversation.
    pub conversation_id: ConversationId,
    /// Stable message id generated before the atomic write.
    pub message_id: MessageId,
}

/// Stable result persisted for idempotent replay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BroadcastReceipt {
    /// Store that sent the batch.
    pub store_id: StoreId,
    /// Individual private deliveries, in request order.
    pub deliveries: Vec<BroadcastDelivery>,
}

/// Input to the all-or-nothing broadcast write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BroadcastWrite {
    /// Current store owner or team member sending the batch.
    pub actor_id: UserId,
    /// Active store on whose behalf the message is sent.
    pub store_id: StoreId,
    /// Validated message text.
    pub body: MessageBody,
    /// Client idempotency key.
    pub idempotency_key: IdempotencyKey,
    /// Canonical request fingerprint.
    pub fingerprint: RequestFingerprint,
    /// Pre-generated private delivery identities.
    pub deliveries: Vec<BroadcastDelivery>,
    /// Shared creation time for the batch.
    pub created_at: DateTime<Utc>,
}

impl BroadcastWrite {
    /// The stable result this write persists when it wins the claim.
    pub fn receipt(&self) -> BroadcastReceipt {
        BroadcastReceipt {
            store_id: self.store_id,
            deliveries: self.deliveries.clone(),
        }
    }
}

/// Result of atomically claiming and sending a broadcast.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BroadcastClaim {
    /// This request won, validated, inserted every message, and committed.
    Started,
    /// This exact request already committed; return its stable result.
    Replayed(BroadcastReceipt),
    /// The key belongs to a different request.
    Conflict,
    /// The same request is currently claimed but not complete.
    InProgress,
}

/// Store-broadcast eligibility and atomic delivery persistence.
#[async_trait]
pub trait ChatBroadcastRepository: Send + Sync {
    /// Lists mutually engaged customers after authorizing the store actor.
    async fn list_eligible(
        &self,
        store_id: StoreId,
        actor_id: UserId,
        before: Option<UserId>,
        limit: u32,
    ) -> Result<Vec<BroadcastRecipient>, DomainError>;

    /// Claims the key, revalidates every recipient, inserts all messages, and
    /// stores the replay receipt in one transaction.
    async fn send_atomic(&self, command: &BroadcastWrite) -> Result<BroadcastClaim, DomainError>;
}

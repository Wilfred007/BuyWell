//! Send one text privately to selected mutually engaged store customers.

use crate::error::UseCaseError;
use kudicall_common::{Clock, IdempotencyKey, MessageId, StoreId, UserId};
use kudicall_domain::messaging::{
    BroadcastClaim, BroadcastDelivery, BroadcastReceipt, BroadcastWrite, ChatBroadcastRepository,
    MessageBody,
};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::wallet::port::RequestFingerprint;
use kudicall_domain::DomainError;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

/// Input for an idempotent private broadcast batch.
#[derive(Debug, Clone)]
pub struct SendBroadcastCommand {
    /// Current store owner or team member.
    pub actor_id: UserId,
    /// Active store sending the messages.
    pub store_id: StoreId,
    /// Selected mutually engaged customers.
    pub recipient_ids: Vec<UserId>,
    /// Shared text body.
    pub body: String,
    /// Client retry key.
    pub idempotency_key: IdempotencyKey,
    /// Canonical request fingerprint.
    pub fingerprint: RequestFingerprint,
}

/// Validates, atomically persists, and publishes a store broadcast.
pub struct SendBroadcast {
    broadcasts: Arc<dyn ChatBroadcastRepository>,
    clock: Arc<dyn Clock>,
    realtime: Arc<dyn RealtimePublisher>,
}

impl SendBroadcast {
    /// Creates the broadcast use case.
    pub fn new(
        broadcasts: Arc<dyn ChatBroadcastRepository>,
        clock: Arc<dyn Clock>,
        realtime: Arc<dyn RealtimePublisher>,
    ) -> Self {
        Self {
            broadcasts,
            clock,
            realtime,
        }
    }

    /// Sends all selected private messages or none, replaying completed keys.
    pub async fn execute(
        &self,
        command: SendBroadcastCommand,
    ) -> Result<BroadcastReceipt, UseCaseError> {
        let mut seen = HashSet::new();
        let recipients: Vec<UserId> = command
            .recipient_ids
            .into_iter()
            .filter(|recipient| seen.insert(*recipient))
            .collect();
        if recipients.is_empty() || recipients.len() > 50 || seen.contains(&command.actor_id) {
            return Err(DomainError::InvalidParticipants.into());
        }

        let wanted: HashSet<UserId> = recipients.iter().copied().collect();
        let mut conversations = HashMap::with_capacity(recipients.len());
        let mut cursor = None;
        while conversations.len() < wanted.len() {
            let page = self
                .broadcasts
                .list_eligible(command.store_id, command.actor_id, cursor, 100)
                .await?;
            if page.is_empty() {
                break;
            }
            cursor = page.last().map(|recipient| recipient.user_id);
            for recipient in page {
                if wanted.contains(&recipient.user_id) {
                    conversations.insert(recipient.user_id, recipient.conversation_id);
                }
            }
        }
        if conversations.len() != wanted.len() {
            return Err(DomainError::ConversationNotFound.into());
        }

        let write = BroadcastWrite {
            actor_id: command.actor_id,
            store_id: command.store_id,
            body: MessageBody::parse(&command.body)?,
            idempotency_key: command.idempotency_key,
            fingerprint: command.fingerprint,
            deliveries: recipients
                .into_iter()
                .map(|recipient_id| BroadcastDelivery {
                    recipient_id,
                    conversation_id: conversations[&recipient_id],
                    message_id: MessageId::generate(),
                })
                .collect(),
            created_at: self.clock.now(),
        };
        let receipt = write.receipt();
        match self.broadcasts.send_atomic(&write).await? {
            BroadcastClaim::Started => {
                for delivery in &receipt.deliveries {
                    let event = RealtimeEvent::MessageSent {
                        conversation_id: delivery.conversation_id,
                        message_id: delivery.message_id,
                        sender_id: command.actor_id,
                    };
                    for user_id in [command.actor_id, delivery.recipient_id] {
                        if let Err(error) = self.realtime.publish(user_id, event.clone()).await {
                            tracing::warn!(%error, "failed to publish broadcast MessageSent");
                        }
                    }
                }
                Ok(receipt)
            }
            BroadcastClaim::Replayed(receipt) => Ok(receipt),
            BroadcastClaim::Conflict => Err(UseCaseError::IdempotencyConflict),
            BroadcastClaim::InProgress => Err(UseCaseError::IdempotencyInFlight),
        }
    }
}

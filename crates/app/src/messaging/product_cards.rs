//! Retained catalog and cart cards, with server-derived snapshots.

use std::sync::Arc;

use kudicall_common::{Clock, ConversationId, MessageId, ProductId, UserId};
use kudicall_domain::messaging::{
    ConversationRepository, MessageDetail, ProductCardKind, ProductCardRepository,
};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};

use crate::error::UseCaseError;

/// Publishes canonical product cards and reconciles sender-owned cart cards.
pub struct ProductCards {
    cards: Arc<dyn ProductCardRepository>,
    conversations: Arc<dyn ConversationRepository>,
    realtime: Arc<dyn RealtimePublisher>,
    clock: Arc<dyn Clock>,
}

impl ProductCards {
    /// Builds the use case over atomic card persistence and message delivery.
    pub fn new(
        cards: Arc<dyn ProductCardRepository>,
        conversations: Arc<dyn ConversationRepository>,
        realtime: Arc<dyn RealtimePublisher>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            cards,
            conversations,
            realtime,
            clock,
        }
    }

    /// Saves a card using authenticated actor and canonical catalog/cart IDs.
    ///
    /// # Transaction boundary
    /// The repository checks conversation/store authority and snapshots the
    /// catalog/cart in one transaction. Realtime delivery follows commit.
    ///
    /// # Errors
    /// Returns domain visibility, membership, catalog or cart errors before
    /// saving, and storage errors if the transaction cannot commit.
    pub async fn send(
        &self,
        conversation_id: ConversationId,
        actor_id: UserId,
        product_id: ProductId,
        kind: ProductCardKind,
    ) -> Result<MessageDetail, UseCaseError> {
        let detail = self
            .cards
            .send(
                conversation_id,
                actor_id,
                product_id,
                kind,
                self.clock.now(),
            )
            .await?;
        self.publish(&detail, false).await;
        Ok(detail)
    }

    /// Refreshes a sender-owned cart card from the current canonical cart.
    ///
    /// # Transaction boundary
    /// The repository retains the previous card before replacing its snapshot
    /// atomically. Absence from the cart marks the card removed. Delivery follows
    /// commit; this operation never changes the cart or transfers money.
    ///
    /// # Errors
    /// Returns domain ownership, visibility, kind, deleted-message or catalog
    /// errors, or a storage error if the transaction cannot commit.
    pub async fn sync_cart(
        &self,
        message_id: MessageId,
        actor_id: UserId,
    ) -> Result<MessageDetail, UseCaseError> {
        let detail = self
            .cards
            .sync_cart(message_id, actor_id, self.clock.now())
            .await?;
        self.publish(&detail, true).await;
        Ok(detail)
    }

    async fn publish(&self, detail: &MessageDetail, edited: bool) {
        let message = &detail.message;
        let participants = match self
            .conversations
            .list_participants(message.conversation_id)
            .await
        {
            Ok(participants) => participants,
            Err(error) => {
                tracing::warn!(%error, message_id = %message.id, "failed to resolve product-card recipients");
                return;
            }
        };
        for participant in participants {
            let event = if edited {
                RealtimeEvent::MessageEdited {
                    conversation_id: message.conversation_id,
                    message_id: message.id,
                    edited_at: message.edited_at.unwrap_or(message.created_at),
                }
            } else {
                RealtimeEvent::MessageSent {
                    conversation_id: message.conversation_id,
                    message_id: message.id,
                    sender_id: message.sender_id,
                }
            };
            if let Err(error) = self.realtime.publish(participant.user_id, event).await {
                tracing::warn!(%error, message_id = %message.id, "failed to publish product-card notice");
            }
        }
    }
}

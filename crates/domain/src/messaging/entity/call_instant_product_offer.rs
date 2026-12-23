//! The [`CallInstantProductOffer`] entity: an instant-product offer
//! presented during a call. Renamed from its original context-neutral
//! design to avoid colliding with the pre-existing, independently-built
//! chat-context [`super::InstantProductOffer`] — the two were built in
//! parallel without cross-awareness and turned out incompatible (different
//! key, different repository shape, different status enum), not just
//! differently named. `InstantProductContext::Conversation` is kept for
//! now (harmless, unused) rather than stripped mid-merge.

use chrono::{DateTime, Utc};
use kudicall_common::{
    CallId, CallInstantProductOfferId, ConversationId, MessageId, ProductId, StoreId, UserId,
};

use crate::error::DomainError;

/// Where an instant-product offer was presented.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstantProductContext {
    /// An offer presented during a call.
    Call(CallId),
    /// An offer presented in a conversation.
    Conversation(ConversationId),
}

/// Recipient decision for an instant-product offer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InstantProductOfferStatus {
    /// No response has been recorded.
    Pending,
    /// The recipient accepted the offer.
    Accepted,
    /// The recipient declined the offer.
    Declined,
}

impl InstantProductOfferStatus {
    /// Stable persisted and wire value.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Accepted => "accepted",
            Self::Declined => "declined",
        }
    }

    /// Parse a stable persisted value.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "pending" => Some(Self::Pending),
            "accepted" => Some(Self::Accepted),
            "declined" => Some(Self::Declined),
            _ => None,
        }
    }
}

/// A product offered by one user to another in a call or conversation.
///
/// The product remains the canonical catalog record. The offer owns only the
/// presentation context and recipient-controlled response lifecycle, allowing
/// the chat slice to reuse the same model without call-specific columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallInstantProductOffer {
    /// Internal offer identifier.
    pub id: CallInstantProductOfferId,
    /// Client-facing handle used by the legacy-compatible routes.
    pub message_id: MessageId,
    /// Call or conversation where the offer was presented.
    pub context: InstantProductContext,
    /// Store whose catalog contains the offered product.
    pub store_id: StoreId,
    /// Offered catalog product.
    pub product_id: ProductId,
    /// User who presented the offer.
    pub sender_id: UserId,
    /// User allowed to accept or decline it.
    pub recipient_id: UserId,
    /// Current recipient decision.
    pub status: InstantProductOfferStatus,
    /// Optional recipient explanation.
    pub response_note: Option<String>,
    /// When the recipient responded.
    pub responded_at: Option<DateTime<Utc>>,
    /// When the offer was created.
    pub created_at: DateTime<Utc>,
}

impl CallInstantProductOffer {
    /// Build a pending offer.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: CallInstantProductOfferId,
        message_id: MessageId,
        context: InstantProductContext,
        store_id: StoreId,
        product_id: ProductId,
        sender_id: UserId,
        recipient_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        if sender_id == recipient_id {
            return Err(DomainError::InstantProductSelfOffer);
        }
        Ok(Self {
            id,
            message_id,
            context,
            store_id,
            product_id,
            sender_id,
            recipient_id,
            status: InstantProductOfferStatus::Pending,
            response_note: None,
            responded_at: None,
            created_at: now,
        })
    }

    /// Record the recipient's first decision.
    pub fn respond(
        &mut self,
        actor: UserId,
        status: InstantProductOfferStatus,
        note: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        if actor != self.recipient_id {
            return Err(DomainError::InstantProductRecipientOnly);
        }
        if status == InstantProductOfferStatus::Pending {
            return Err(DomainError::InvalidInstantProductResponse);
        }
        if self.status != InstantProductOfferStatus::Pending {
            return Err(DomainError::InstantProductAlreadyResponded);
        }
        self.status = status;
        self.response_note = note;
        self.responded_at = Some(now);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn now() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn offer() -> CallInstantProductOffer {
        CallInstantProductOffer::new(
            CallInstantProductOfferId::generate(),
            MessageId::generate(),
            InstantProductContext::Call(CallId::generate()),
            StoreId::generate(),
            ProductId::generate(),
            UserId::generate(),
            UserId::generate(),
            now(),
        )
        .unwrap()
    }

    #[test]
    fn only_the_recipient_can_make_the_first_terminal_decision() {
        let mut offer = offer();
        assert_eq!(
            offer.respond(
                UserId::generate(),
                InstantProductOfferStatus::Accepted,
                None,
                now()
            ),
            Err(DomainError::InstantProductRecipientOnly)
        );
        let recipient = offer.recipient_id;
        offer
            .respond(
                recipient,
                InstantProductOfferStatus::Declined,
                Some("not today".to_string()),
                now(),
            )
            .unwrap();
        assert_eq!(offer.status, InstantProductOfferStatus::Declined);
        assert_eq!(
            offer.respond(recipient, InstantProductOfferStatus::Accepted, None, now()),
            Err(DomainError::InstantProductAlreadyResponded)
        );
    }
}

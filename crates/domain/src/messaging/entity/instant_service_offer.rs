//! The [`InstantServiceOffer`] entity: a one-off service offer a store team
//! member sends into a chat conversation. Mirrors
//! [`crate::messaging::entity::InstantProductOffer`]'s shape, minus
//! conversion tracking — legacy's `instant_service_handler.rs` never grew a
//! convert-to-permanent-listing or mark-as-converted route the way the
//! product side did, so there is nothing to port for that surface.

use chrono::{DateTime, Utc};
use kudicall_common::{ConversationId, InstantServiceOfferId, StoreId, UserId};

use crate::commerce::value_object::Price;
use crate::error::DomainError;
use crate::messaging::value_object::OfferStatus;

/// A one-off service offer sent into a conversation, tracked through
/// response.
#[derive(Debug, Clone, PartialEq)]
pub struct InstantServiceOffer {
    /// This offer's identifier.
    pub id: InstantServiceOfferId,
    /// The conversation it was sent into.
    pub conversation_id: ConversationId,
    /// The store it was offered on behalf of.
    pub store_id: StoreId,
    /// The team member who sent it.
    pub created_by_user_id: UserId,
    /// The offered service's name.
    pub service_name: String,
    /// Optional longer description.
    pub description: Option<String>,
    /// The offered price.
    pub price: Price,
    /// The offer's response lifecycle.
    pub status: OfferStatus,
    /// When the recipient responded, if they have.
    pub responded_at: Option<DateTime<Utc>>,
    /// An optional note left with the response.
    pub response_note: Option<String>,
    /// Past this instant, the offer can no longer be responded to.
    pub expires_at: DateTime<Utc>,
    /// When the offer was created.
    pub created_at: DateTime<Utc>,
    /// When the offer was last updated.
    pub updated_at: DateTime<Utc>,
}

impl InstantServiceOffer {
    /// Build a freshly sent, pending offer.
    ///
    /// # Errors
    /// [`DomainError::InvalidInstantOfferName`] if `service_name` is empty
    /// (after trimming) or longer than 200 characters.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: InstantServiceOfferId,
        conversation_id: ConversationId,
        store_id: StoreId,
        created_by_user_id: UserId,
        service_name: String,
        description: Option<String>,
        price: Price,
        expires_at: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        let service_name = service_name.trim().to_string();
        if service_name.is_empty() || service_name.chars().count() > 200 {
            return Err(DomainError::InvalidInstantOfferName);
        }
        Ok(Self {
            id,
            conversation_id,
            store_id,
            created_by_user_id,
            service_name,
            description,
            price,
            status: OfferStatus::Pending,
            responded_at: None,
            response_note: None,
            expires_at,
            created_at: now,
            updated_at: now,
        })
    }

    /// Whether `now` is past this offer's expiry.
    pub fn is_expired(&self, now: DateTime<Utc>) -> bool {
        now > self.expires_at
    }

    /// Record the recipient's response.
    ///
    /// # Errors
    /// [`DomainError::InvalidInstantOfferTransition`] if not currently
    /// `Pending`.
    pub fn respond(
        &mut self,
        accept: bool,
        note: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        let next = if accept {
            OfferStatus::Accepted
        } else {
            OfferStatus::Declined
        };
        if !self.status.can_transition_to(next) {
            return Err(DomainError::InvalidInstantOfferTransition {
                from: self.status,
                to: next,
            });
        }
        self.status = next;
        self.responded_at = Some(now);
        self.response_note = note;
        self.updated_at = now;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};
    use kudicall_common::{Currency, Money};
    use rust_decimal::dec;

    fn now() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn price(amount: rust_decimal::Decimal) -> Price {
        Price::new(Money::new(amount, Currency::Ngn).unwrap()).unwrap()
    }

    fn offer() -> InstantServiceOffer {
        InstantServiceOffer::new(
            InstantServiceOfferId::generate(),
            ConversationId::generate(),
            StoreId::generate(),
            UserId::generate(),
            "Hair styling".to_string(),
            None,
            price(dec!(3500.00)),
            now() + Duration::hours(24),
            now(),
        )
        .unwrap()
    }

    #[test]
    fn new_builds_a_pending_offer() {
        assert_eq!(offer().status, OfferStatus::Pending);
    }

    #[test]
    fn new_trims_and_rejects_an_empty_name() {
        let err = InstantServiceOffer::new(
            InstantServiceOfferId::generate(),
            ConversationId::generate(),
            StoreId::generate(),
            UserId::generate(),
            "   ".to_string(),
            None,
            price(dec!(1)),
            now() + Duration::hours(24),
            now(),
        )
        .unwrap_err();
        assert_eq!(err, DomainError::InvalidInstantOfferName);
    }

    #[test]
    fn respond_accept_transitions_to_accepted() {
        let mut o = offer();
        o.respond(true, None, now()).unwrap();
        assert_eq!(o.status, OfferStatus::Accepted);
    }

    #[test]
    fn responding_twice_is_an_error() {
        let mut o = offer();
        o.respond(true, None, now()).unwrap();
        let err = o.respond(false, None, now()).unwrap_err();
        assert_eq!(
            err,
            DomainError::InvalidInstantOfferTransition {
                from: OfferStatus::Accepted,
                to: OfferStatus::Declined,
            }
        );
    }

    #[test]
    fn is_expired_checks_against_now() {
        let o = offer();
        assert!(!o.is_expired(now()));
        assert!(o.is_expired(now() + Duration::hours(25)));
    }
}

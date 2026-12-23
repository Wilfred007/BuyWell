//! The [`InstantProductOffer`] entity: a one-off product offer a store team
//! member sends into a chat conversation. Mirrors legacy's
//! `instant_product_messages` table (`crates/legacy/src/services/
//! instant_product_service.rs`), narrowed to the fields this rebuild's
//! simpler `Product` entity supports — legacy's complimentary/extras
//! group attachments are commerce-catalog complexity this rebuild's
//! product model deliberately does not have (see `commerce::entity::Product`'s
//! own doc: "no variants, no options"), so they are not ported. Flagged for
//! owner sign-off in the PR description rather than inventing that
//! complexity unreviewed.
//!
//! Unlike legacy, this offer is not wrapped in a `Message` row — this
//! rebuild's `Message` entity is plain text only (see
//! `crate::messaging::entity::Message`), so, mirroring how
//! `LocationSharingSession` handled the same gap, the offer is its own
//! entity addressed by its own id and delivered to the recipient purely
//! over the realtime channel, not as a persisted chat message.

use chrono::{DateTime, Utc};
use kudicall_common::{
    ConversationId, InstantProductOfferId, Money, OrderId, ProductId, StoreId, UserId,
};

use crate::commerce::value_object::Price;
use crate::error::DomainError;
use crate::messaging::value_object::OfferStatus;

/// A one-off product offer sent into a conversation, tracked through
/// response and (optionally) conversion into a sale.
#[derive(Debug, Clone, PartialEq)]
pub struct InstantProductOffer {
    /// This offer's identifier.
    pub id: InstantProductOfferId,
    /// The conversation it was sent into.
    pub conversation_id: ConversationId,
    /// The store it was offered on behalf of.
    pub store_id: StoreId,
    /// The team member who sent it.
    pub created_by_user_id: UserId,
    /// The offered product's name.
    pub product_name: String,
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
    /// The catalog product this offer was saved as, if a team member has
    /// converted it into a permanent listing.
    pub saved_product_id: Option<ProductId>,
    /// The order this offer led to, if a team member has recorded one.
    pub order_id: Option<OrderId>,
    /// The recorded sale amount, if a team member has recorded one.
    pub conversion_value: Option<Money>,
    /// When a team member recorded the conversion, if they have.
    pub converted_at: Option<DateTime<Utc>>,
    /// Past this instant, the offer can no longer be responded to.
    pub expires_at: DateTime<Utc>,
    /// When the offer was created.
    pub created_at: DateTime<Utc>,
    /// When the offer was last updated.
    pub updated_at: DateTime<Utc>,
}

impl InstantProductOffer {
    /// Build a freshly sent, pending offer.
    ///
    /// # Errors
    /// [`DomainError::InvalidInstantOfferName`] if `product_name` is empty
    /// (after trimming) or longer than 200 characters.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        id: InstantProductOfferId,
        conversation_id: ConversationId,
        store_id: StoreId,
        created_by_user_id: UserId,
        product_name: String,
        description: Option<String>,
        price: Price,
        expires_at: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Result<Self, DomainError> {
        let product_name = product_name.trim().to_string();
        if product_name.is_empty() || product_name.chars().count() > 200 {
            return Err(DomainError::InvalidInstantOfferName);
        }
        Ok(Self {
            id,
            conversation_id,
            store_id,
            created_by_user_id,
            product_name,
            description,
            price,
            status: OfferStatus::Pending,
            responded_at: None,
            response_note: None,
            saved_product_id: None,
            order_id: None,
            conversion_value: None,
            converted_at: None,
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

    /// Record that this offer has been saved as a permanent catalog
    /// product. Idempotent at the domain level — the app-layer use case is
    /// responsible for not creating a second `Product` if this is already
    /// set.
    pub fn mark_saved(&mut self, product_id: ProductId, now: DateTime<Utc>) {
        self.saved_product_id = Some(product_id);
        self.updated_at = now;
    }

    /// Record that this offer led to a completed sale.
    ///
    /// # Errors
    /// [`DomainError::InstantOfferNotAccepted`] if the recipient has not
    /// accepted this offer.
    pub fn mark_converted(
        &mut self,
        order_id: OrderId,
        conversion_value: Money,
        now: DateTime<Utc>,
    ) -> Result<(), DomainError> {
        if self.status != OfferStatus::Accepted {
            return Err(DomainError::InstantOfferNotAccepted);
        }
        self.order_id = Some(order_id);
        self.conversion_value = Some(conversion_value);
        self.converted_at = Some(now);
        self.updated_at = now;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{Duration, TimeZone};
    use kudicall_common::Currency;
    use rust_decimal::dec;

    fn now() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn price(amount: rust_decimal::Decimal) -> Price {
        Price::new(Money::new(amount, Currency::Ngn).unwrap()).unwrap()
    }

    fn offer() -> InstantProductOffer {
        InstantProductOffer::new(
            InstantProductOfferId::generate(),
            ConversationId::generate(),
            StoreId::generate(),
            UserId::generate(),
            "Ankara fabric, 6 yards".to_string(),
            None,
            price(dec!(2500.00)),
            now() + Duration::hours(24),
            now(),
        )
        .unwrap()
    }

    #[test]
    fn new_builds_a_pending_offer() {
        let o = offer();
        assert_eq!(o.status, OfferStatus::Pending);
        assert!(o.saved_product_id.is_none());
    }

    #[test]
    fn new_trims_and_rejects_an_empty_name() {
        let err = InstantProductOffer::new(
            InstantProductOfferId::generate(),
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
    fn new_rejects_a_name_over_200_chars() {
        let err = InstantProductOffer::new(
            InstantProductOfferId::generate(),
            ConversationId::generate(),
            StoreId::generate(),
            UserId::generate(),
            "x".repeat(201),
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
        o.respond(true, Some("sounds good".to_string()), now())
            .unwrap();
        assert_eq!(o.status, OfferStatus::Accepted);
        assert_eq!(o.responded_at, Some(now()));
        assert_eq!(o.response_note.as_deref(), Some("sounds good"));
    }

    #[test]
    fn respond_decline_transitions_to_declined() {
        let mut o = offer();
        o.respond(false, None, now()).unwrap();
        assert_eq!(o.status, OfferStatus::Declined);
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
    fn mark_saved_sets_the_product_id() {
        let mut o = offer();
        let product_id = ProductId::generate();
        o.mark_saved(product_id, now());
        assert_eq!(o.saved_product_id, Some(product_id));
    }

    #[test]
    fn mark_converted_requires_accepted() {
        let mut o = offer();
        let err = o
            .mark_converted(
                OrderId::generate(),
                Money::new(dec!(2500.00), Currency::Ngn).unwrap(),
                now(),
            )
            .unwrap_err();
        assert_eq!(err, DomainError::InstantOfferNotAccepted);
    }

    #[test]
    fn mark_converted_after_accept_records_the_sale() {
        let mut o = offer();
        o.respond(true, None, now()).unwrap();
        let order_id = OrderId::generate();
        let value = Money::new(dec!(2500.00), Currency::Ngn).unwrap();
        o.mark_converted(order_id, value, now()).unwrap();
        assert_eq!(o.order_id, Some(order_id));
        assert_eq!(o.conversion_value, Some(value));
        assert_eq!(o.converted_at, Some(now()));
    }

    #[test]
    fn is_expired_checks_against_now() {
        let o = offer();
        assert!(!o.is_expired(now()));
        assert!(o.is_expired(now() + Duration::hours(25)));
    }
}

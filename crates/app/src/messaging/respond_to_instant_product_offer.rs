//! [`RespondToInstantProductOffer`]: accept or decline an instant-product
//! offer. Legacy does not push a realtime notification on response, so
//! neither does this use case.

use std::sync::Arc;

use kudicall_common::{Clock, InstantProductOfferId, UserId};
use kudicall_domain::messaging::{InstantProductOffer, InstantProductOfferRepository};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Input for responding to an instant-product offer.
#[derive(Debug)]
pub struct RespondToInstantProductOfferCommand {
    /// The offer being responded to.
    pub offer_id: InstantProductOfferId,
    /// The responding user. Must be a conversation participant other than
    /// the offer's sender.
    pub responder_id: UserId,
    /// `true` to accept, `false` to decline.
    pub accept: bool,
    /// An optional note left with the response.
    pub note: Option<String>,
}

/// Responds to an instant-product offer.
pub struct RespondToInstantProductOffer {
    offers: Arc<dyn InstantProductOfferRepository>,
    clock: Arc<dyn Clock>,
}

impl RespondToInstantProductOffer {
    /// Build the use case.
    pub fn new(offers: Arc<dyn InstantProductOfferRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { offers, clock }
    }

    /// # Errors
    /// - [`DomainError::InstantProductOfferNotFound`] if no such offer
    ///   exists, `cmd.responder_id` is not a participant of its
    ///   conversation, or `cmd.responder_id` is the offer's own sender.
    /// - [`DomainError::InvalidInstantOfferTransition`] if the offer has
    ///   already been responded to.
    pub async fn execute(
        &self,
        cmd: RespondToInstantProductOfferCommand,
    ) -> Result<InstantProductOffer, UseCaseError> {
        let mut offer = self
            .offers
            .find_for_participant(cmd.offer_id, cmd.responder_id)
            .await?
            .ok_or(DomainError::InstantProductOfferNotFound)?;

        // The sender cannot respond to their own offer — mirrors legacy's
        // `validate_recipient`, which excludes the message's own sender.
        if offer.created_by_user_id == cmd.responder_id {
            return Err(DomainError::InstantProductOfferNotFound.into());
        }

        let now = self.clock.now();
        offer.respond(cmd.accept, cmd.note, now)?;
        self.offers.save(&offer).await?;

        Ok(offer)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_common::{ConversationId, Currency, Money, StoreId, TestClock};
    use kudicall_domain::commerce::Price;
    use kudicall_domain::messaging::ConversationParticipant as Participant;
    use kudicall_domain::messaging::InstantProductOffer as Offer;
    use kudicall_domain::messaging::OfferStatus;
    use rust_decimal::dec;

    use super::*;
    use crate::messaging::testing::{FakeInstantProductOfferRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn seeded(
        conversation_id: ConversationId,
        sender: UserId,
        recipient: UserId,
    ) -> (SharedStore, Offer) {
        let offer = Offer::new(
            InstantProductOfferId::generate(),
            conversation_id,
            StoreId::generate(),
            sender,
            "Ankara fabric".to_string(),
            None,
            Price::new(Money::new(dec!(2500.00), Currency::Ngn).unwrap()).unwrap(),
            t0() + chrono::Duration::hours(24),
            t0(),
        )
        .unwrap();
        let store: SharedStore = Arc::new(Mutex::new(Store {
            instant_product_offers: vec![offer.clone()],
            participants: vec![
                Participant::new(conversation_id, sender, t0()),
                Participant::new(conversation_id, recipient, t0()),
            ],
            ..Default::default()
        }));
        (store, offer)
    }

    #[tokio::test]
    async fn recipient_can_accept() {
        let conversation_id = ConversationId::generate();
        let sender = UserId::generate();
        let recipient = UserId::generate();
        let (store, offer) = seeded(conversation_id, sender, recipient);
        let uc = RespondToInstantProductOffer::new(
            Arc::new(FakeInstantProductOfferRepository { store }),
            Arc::new(TestClock::new(t0())),
        );

        let updated = uc
            .execute(RespondToInstantProductOfferCommand {
                offer_id: offer.id,
                responder_id: recipient,
                accept: true,
                note: Some("yes please".to_string()),
            })
            .await
            .unwrap();

        assert_eq!(updated.status, OfferStatus::Accepted);
        assert_eq!(updated.response_note.as_deref(), Some("yes please"));
    }

    #[tokio::test]
    async fn recipient_can_decline() {
        let conversation_id = ConversationId::generate();
        let sender = UserId::generate();
        let recipient = UserId::generate();
        let (store, offer) = seeded(conversation_id, sender, recipient);
        let uc = RespondToInstantProductOffer::new(
            Arc::new(FakeInstantProductOfferRepository { store }),
            Arc::new(TestClock::new(t0())),
        );

        let updated = uc
            .execute(RespondToInstantProductOfferCommand {
                offer_id: offer.id,
                responder_id: recipient,
                accept: false,
                note: None,
            })
            .await
            .unwrap();

        assert_eq!(updated.status, OfferStatus::Declined);
    }

    #[tokio::test]
    async fn the_sender_cannot_respond_to_their_own_offer() {
        let conversation_id = ConversationId::generate();
        let sender = UserId::generate();
        let recipient = UserId::generate();
        let (store, offer) = seeded(conversation_id, sender, recipient);
        let uc = RespondToInstantProductOffer::new(
            Arc::new(FakeInstantProductOfferRepository { store }),
            Arc::new(TestClock::new(t0())),
        );

        let err = uc
            .execute(RespondToInstantProductOfferCommand {
                offer_id: offer.id,
                responder_id: sender,
                accept: true,
                note: None,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InstantProductOfferNotFound)
        ));
    }

    #[tokio::test]
    async fn responding_twice_is_an_error() {
        let conversation_id = ConversationId::generate();
        let sender = UserId::generate();
        let recipient = UserId::generate();
        let (store, offer) = seeded(conversation_id, sender, recipient);
        let uc = RespondToInstantProductOffer::new(
            Arc::new(FakeInstantProductOfferRepository { store }),
            Arc::new(TestClock::new(t0())),
        );
        uc.execute(RespondToInstantProductOfferCommand {
            offer_id: offer.id,
            responder_id: recipient,
            accept: true,
            note: None,
        })
        .await
        .unwrap();

        let err = uc
            .execute(RespondToInstantProductOfferCommand {
                offer_id: offer.id,
                responder_id: recipient,
                accept: false,
                note: None,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InvalidInstantOfferTransition { .. })
        ));
    }
}

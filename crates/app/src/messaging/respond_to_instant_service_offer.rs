//! [`RespondToInstantServiceOffer`]: accept or decline an instant-service
//! offer. Mirrors
//! [`crate::messaging::respond_to_instant_product_offer::RespondToInstantProductOffer`].

use std::sync::Arc;

use kudicall_common::{Clock, InstantServiceOfferId, UserId};
use kudicall_domain::messaging::{InstantServiceOffer, InstantServiceOfferRepository};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Input for responding to an instant-service offer.
#[derive(Debug)]
pub struct RespondToInstantServiceOfferCommand {
    /// The offer being responded to.
    pub offer_id: InstantServiceOfferId,
    /// The responding user. Must be a conversation participant other than
    /// the offer's sender.
    pub responder_id: UserId,
    /// `true` to accept, `false` to decline.
    pub accept: bool,
    /// An optional note left with the response.
    pub note: Option<String>,
}

/// Responds to an instant-service offer.
pub struct RespondToInstantServiceOffer {
    offers: Arc<dyn InstantServiceOfferRepository>,
    clock: Arc<dyn Clock>,
}

impl RespondToInstantServiceOffer {
    /// Build the use case.
    pub fn new(offers: Arc<dyn InstantServiceOfferRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { offers, clock }
    }

    /// # Errors
    /// - [`DomainError::InstantServiceOfferNotFound`] if no such offer
    ///   exists, `cmd.responder_id` is not a participant of its
    ///   conversation, or `cmd.responder_id` is the offer's own sender.
    /// - [`DomainError::InvalidInstantOfferTransition`] if the offer has
    ///   already been responded to.
    pub async fn execute(
        &self,
        cmd: RespondToInstantServiceOfferCommand,
    ) -> Result<InstantServiceOffer, UseCaseError> {
        let mut offer = self
            .offers
            .find_for_participant(cmd.offer_id, cmd.responder_id)
            .await?
            .ok_or(DomainError::InstantServiceOfferNotFound)?;

        if offer.created_by_user_id == cmd.responder_id {
            return Err(DomainError::InstantServiceOfferNotFound.into());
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
    use kudicall_domain::messaging::InstantServiceOffer as Offer;
    use kudicall_domain::messaging::OfferStatus;
    use rust_decimal::dec;

    use super::*;
    use crate::messaging::testing::{FakeInstantServiceOfferRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn seeded(
        conversation_id: ConversationId,
        sender: UserId,
        recipient: UserId,
    ) -> (SharedStore, Offer) {
        let offer = Offer::new(
            InstantServiceOfferId::generate(),
            conversation_id,
            StoreId::generate(),
            sender,
            "Hair styling".to_string(),
            None,
            Price::new(Money::new(dec!(3500.00), Currency::Ngn).unwrap()).unwrap(),
            t0() + chrono::Duration::hours(24),
            t0(),
        )
        .unwrap();
        let store: SharedStore = Arc::new(Mutex::new(Store {
            instant_service_offers: vec![offer.clone()],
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
        let uc = RespondToInstantServiceOffer::new(
            Arc::new(FakeInstantServiceOfferRepository { store }),
            Arc::new(TestClock::new(t0())),
        );

        let updated = uc
            .execute(RespondToInstantServiceOfferCommand {
                offer_id: offer.id,
                responder_id: recipient,
                accept: true,
                note: None,
            })
            .await
            .unwrap();

        assert_eq!(updated.status, OfferStatus::Accepted);
    }

    #[tokio::test]
    async fn the_sender_cannot_respond_to_their_own_offer() {
        let conversation_id = ConversationId::generate();
        let sender = UserId::generate();
        let recipient = UserId::generate();
        let (store, offer) = seeded(conversation_id, sender, recipient);
        let uc = RespondToInstantServiceOffer::new(
            Arc::new(FakeInstantServiceOfferRepository { store }),
            Arc::new(TestClock::new(t0())),
        );

        let err = uc
            .execute(RespondToInstantServiceOfferCommand {
                offer_id: offer.id,
                responder_id: sender,
                accept: true,
                note: None,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InstantServiceOfferNotFound)
        ));
    }
}

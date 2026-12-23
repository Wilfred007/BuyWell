//! [`GetInstantProductOffer`]: read one instant-product offer.

use std::sync::Arc;

use kudicall_common::{InstantProductOfferId, UserId};
use kudicall_domain::messaging::{InstantProductOffer, InstantProductOfferRepository};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Reads a single instant-product offer, scoped to a participant of its
/// conversation.
pub struct GetInstantProductOffer {
    offers: Arc<dyn InstantProductOfferRepository>,
}

impl GetInstantProductOffer {
    /// Build the use case.
    pub fn new(offers: Arc<dyn InstantProductOfferRepository>) -> Self {
        Self { offers }
    }

    /// # Errors
    /// [`DomainError::InstantProductOfferNotFound`] if no such offer
    /// exists, or `user_id` is not a participant of its conversation.
    pub async fn execute(
        &self,
        id: InstantProductOfferId,
        user_id: UserId,
    ) -> Result<InstantProductOffer, UseCaseError> {
        self.offers
            .find_for_participant(id, user_id)
            .await?
            .ok_or_else(|| DomainError::InstantProductOfferNotFound.into())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_common::{ConversationId, Currency, Money, StoreId};
    use kudicall_domain::commerce::Price;
    use kudicall_domain::messaging::ConversationParticipant as Participant;
    use kudicall_domain::messaging::InstantProductOffer as Offer;
    use rust_decimal::dec;

    use super::*;
    use crate::messaging::testing::{FakeInstantProductOfferRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn seeded_offer(conversation_id: ConversationId, sender: UserId) -> Offer {
        Offer::new(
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
        .unwrap()
    }

    #[tokio::test]
    async fn returns_the_offer_for_a_participant() {
        let conversation_id = ConversationId::generate();
        let sender = UserId::generate();
        let recipient = UserId::generate();
        let offer = seeded_offer(conversation_id, sender);
        let store: SharedStore = Arc::new(Mutex::new(Store {
            instant_product_offers: vec![offer.clone()],
            participants: vec![
                Participant::new(conversation_id, sender, t0()),
                Participant::new(conversation_id, recipient, t0()),
            ],
            ..Default::default()
        }));
        let uc = GetInstantProductOffer::new(Arc::new(FakeInstantProductOfferRepository { store }));

        let found = uc.execute(offer.id, recipient).await.unwrap();
        assert_eq!(found.id, offer.id);
    }

    #[tokio::test]
    async fn rejects_a_non_participant() {
        let conversation_id = ConversationId::generate();
        let sender = UserId::generate();
        let stranger = UserId::generate();
        let offer = seeded_offer(conversation_id, sender);
        let store: SharedStore = Arc::new(Mutex::new(Store {
            instant_product_offers: vec![offer.clone()],
            participants: vec![Participant::new(conversation_id, sender, t0())],
            ..Default::default()
        }));
        let uc = GetInstantProductOffer::new(Arc::new(FakeInstantProductOfferRepository { store }));

        let err = uc.execute(offer.id, stranger).await.unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InstantProductOfferNotFound)
        ));
    }
}

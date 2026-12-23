//! [`MarkInstantProductOfferConverted`]: record that an accepted
//! instant-product offer led to a completed sale. Purely a bookkeeping
//! annotation — the order itself, and any money movement it involved, is
//! recorded elsewhere (the order/escrow flow); this only links the offer to
//! it for reporting.

use std::sync::Arc;

use kudicall_common::{Clock, InstantProductOfferId, Money, OrderId, UserId};
use kudicall_domain::commerce::StoreTeamMemberRepository;
use kudicall_domain::messaging::{InstantProductOffer, InstantProductOfferRepository};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Input for recording an instant-product offer's conversion.
#[derive(Debug)]
pub struct MarkInstantProductOfferConvertedCommand {
    /// The offer that led to a sale.
    pub offer_id: InstantProductOfferId,
    /// The team member recording it.
    pub actor_id: UserId,
    /// The order the sale was recorded against.
    pub order_id: OrderId,
    /// The sale amount.
    pub conversion_value: Money,
}

/// Records an instant-product offer's conversion into a completed sale.
pub struct MarkInstantProductOfferConverted {
    offers: Arc<dyn InstantProductOfferRepository>,
    team_members: Arc<dyn StoreTeamMemberRepository>,
    clock: Arc<dyn Clock>,
}

impl MarkInstantProductOfferConverted {
    /// Build the use case.
    pub fn new(
        offers: Arc<dyn InstantProductOfferRepository>,
        team_members: Arc<dyn StoreTeamMemberRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            offers,
            team_members,
            clock,
        }
    }

    /// # Errors
    /// - [`DomainError::InstantProductOfferNotFound`] if no such offer
    ///   exists.
    /// - [`DomainError::NotAuthorizedForStore`] if `cmd.actor_id` is not a
    ///   member of the offer's store team.
    /// - [`DomainError::InstantOfferNotAccepted`] if the offer's recipient
    ///   has not accepted it.
    pub async fn execute(
        &self,
        cmd: MarkInstantProductOfferConvertedCommand,
    ) -> Result<InstantProductOffer, UseCaseError> {
        let mut offer = self
            .offers
            .find_by_id(cmd.offer_id)
            .await?
            .ok_or(DomainError::InstantProductOfferNotFound)?;

        let membership = self.team_members.find(offer.store_id, cmd.actor_id).await?;
        if membership.is_none() {
            return Err(DomainError::NotAuthorizedForStore.into());
        }

        let now = self.clock.now();
        offer.mark_converted(cmd.order_id, cmd.conversion_value, now)?;
        self.offers.save(&offer).await?;

        Ok(offer)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_common::{ConversationId, Currency, StoreId, TestClock};
    use kudicall_domain::commerce::{Price, StoreTeamMember, TeamRole};
    use kudicall_domain::messaging::InstantProductOffer as Offer;
    use rust_decimal::dec;

    use super::*;
    use crate::commerce::testing::{Db as CommerceDb, InMemoryStoreTeamMemberRepository};
    use crate::messaging::testing::{FakeInstantProductOfferRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn seeded(store_id: StoreId, sender: UserId, accepted: bool) -> (SharedStore, Offer) {
        let mut offer = Offer::new(
            InstantProductOfferId::generate(),
            ConversationId::generate(),
            store_id,
            sender,
            "Ankara fabric".to_string(),
            None,
            Price::new(Money::new(dec!(2500.00), Currency::Ngn).unwrap()).unwrap(),
            t0() + chrono::Duration::hours(24),
            t0(),
        )
        .unwrap();
        if accepted {
            offer.respond(true, None, t0()).unwrap();
        }
        let store: SharedStore = Arc::new(Mutex::new(Store {
            instant_product_offers: vec![offer.clone()],
            ..Default::default()
        }));
        (store, offer)
    }

    #[tokio::test]
    async fn records_the_conversion_on_an_accepted_offer() {
        let store_id = StoreId::generate();
        let sender = UserId::generate();
        let (store, offer) = seeded(store_id, sender, true);
        let commerce_db = Arc::new(Mutex::new(CommerceDb {
            team_members: vec![StoreTeamMember::new(
                store_id,
                sender,
                TeamRole::Owner,
                t0(),
            )],
            ..Default::default()
        }));
        let uc = MarkInstantProductOfferConverted::new(
            Arc::new(FakeInstantProductOfferRepository { store }),
            Arc::new(InMemoryStoreTeamMemberRepository { db: commerce_db }),
            Arc::new(TestClock::new(t0())),
        );
        let order_id = OrderId::generate();
        let value = Money::new(dec!(2500.00), Currency::Ngn).unwrap();

        let updated = uc
            .execute(MarkInstantProductOfferConvertedCommand {
                offer_id: offer.id,
                actor_id: sender,
                order_id,
                conversion_value: value,
            })
            .await
            .unwrap();

        assert_eq!(updated.order_id, Some(order_id));
        assert_eq!(updated.conversion_value, Some(value));
    }

    #[tokio::test]
    async fn rejects_an_unaccepted_offer() {
        let store_id = StoreId::generate();
        let sender = UserId::generate();
        let (store, offer) = seeded(store_id, sender, false);
        let commerce_db = Arc::new(Mutex::new(CommerceDb {
            team_members: vec![StoreTeamMember::new(
                store_id,
                sender,
                TeamRole::Owner,
                t0(),
            )],
            ..Default::default()
        }));
        let uc = MarkInstantProductOfferConverted::new(
            Arc::new(FakeInstantProductOfferRepository { store }),
            Arc::new(InMemoryStoreTeamMemberRepository { db: commerce_db }),
            Arc::new(TestClock::new(t0())),
        );

        let err = uc
            .execute(MarkInstantProductOfferConvertedCommand {
                offer_id: offer.id,
                actor_id: sender,
                order_id: OrderId::generate(),
                conversion_value: Money::new(dec!(2500.00), Currency::Ngn).unwrap(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InstantOfferNotAccepted)
        ));
    }

    #[tokio::test]
    async fn rejects_a_non_team_member() {
        let store_id = StoreId::generate();
        let sender = UserId::generate();
        let stranger = UserId::generate();
        let (store, offer) = seeded(store_id, sender, true);
        let commerce_db = Arc::new(Mutex::new(CommerceDb::default()));
        let uc = MarkInstantProductOfferConverted::new(
            Arc::new(FakeInstantProductOfferRepository { store }),
            Arc::new(InMemoryStoreTeamMemberRepository { db: commerce_db }),
            Arc::new(TestClock::new(t0())),
        );

        let err = uc
            .execute(MarkInstantProductOfferConvertedCommand {
                offer_id: offer.id,
                actor_id: stranger,
                order_id: OrderId::generate(),
                conversion_value: Money::new(dec!(2500.00), Currency::Ngn).unwrap(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAuthorizedForStore)
        ));
    }
}

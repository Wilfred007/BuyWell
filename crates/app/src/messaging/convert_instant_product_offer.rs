//! [`ConvertInstantProductOffer`]: save an instant-product offer as a
//! permanent catalog product.

use std::sync::Arc;

use kudicall_common::{Clock, InstantProductOfferId, ProductId, UserId};
use kudicall_domain::commerce::{Product, ProductRepository, StoreTeamMemberRepository};
use kudicall_domain::messaging::InstantProductOfferRepository;
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Converts an instant-product offer into a permanent catalog product.
/// Idempotent: converting an already-saved offer returns the existing
/// product id without creating a duplicate, mirroring legacy.
pub struct ConvertInstantProductOffer {
    offers: Arc<dyn InstantProductOfferRepository>,
    products: Arc<dyn ProductRepository>,
    team_members: Arc<dyn StoreTeamMemberRepository>,
    clock: Arc<dyn Clock>,
}

impl ConvertInstantProductOffer {
    /// Build the use case.
    pub fn new(
        offers: Arc<dyn InstantProductOfferRepository>,
        products: Arc<dyn ProductRepository>,
        team_members: Arc<dyn StoreTeamMemberRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            offers,
            products,
            team_members,
            clock,
        }
    }

    /// # Errors
    /// - [`DomainError::InstantProductOfferNotFound`] if no such offer
    ///   exists.
    /// - [`DomainError::NotAuthorizedForStore`] if `actor_id` is not a
    ///   member of the offer's store team.
    pub async fn execute(
        &self,
        offer_id: InstantProductOfferId,
        actor_id: UserId,
    ) -> Result<ProductId, UseCaseError> {
        let mut offer = self
            .offers
            .find_by_id(offer_id)
            .await?
            .ok_or(DomainError::InstantProductOfferNotFound)?;

        if let Some(existing) = offer.saved_product_id {
            return Ok(existing);
        }

        let membership = self.team_members.find(offer.store_id, actor_id).await?;
        if membership.is_none() {
            return Err(DomainError::NotAuthorizedForStore.into());
        }

        let now = self.clock.now();
        let product = Product::new(
            ProductId::generate(),
            offer.store_id,
            offer.product_name.clone(),
            offer.description.clone(),
            offer.price,
            now,
        );
        self.products.save(&product).await?;

        offer.mark_saved(product.id, now);
        self.offers.save(&offer).await?;

        Ok(product.id)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_common::{ConversationId, Currency, Money, StoreId, TestClock};
    use kudicall_domain::commerce::{Price, StoreTeamMember, TeamRole};
    use kudicall_domain::messaging::InstantProductOffer as Offer;
    use rust_decimal::dec;

    use super::*;
    use crate::commerce::testing::{
        Db as CommerceDb, InMemoryProductRepository, InMemoryStoreTeamMemberRepository,
    };
    use crate::messaging::testing::{FakeInstantProductOfferRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn seeded(store_id: StoreId, sender: UserId) -> (SharedStore, Offer) {
        let offer = Offer::new(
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
        let store: SharedStore = Arc::new(Mutex::new(Store {
            instant_product_offers: vec![offer.clone()],
            ..Default::default()
        }));
        (store, offer)
    }

    #[tokio::test]
    async fn a_team_member_can_convert_the_offer_into_a_product() {
        let store_id = StoreId::generate();
        let sender = UserId::generate();
        let (store, offer) = seeded(store_id, sender);
        let commerce_db = Arc::new(Mutex::new(CommerceDb {
            team_members: vec![StoreTeamMember::new(
                store_id,
                sender,
                TeamRole::Owner,
                t0(),
            )],
            ..Default::default()
        }));
        let uc = ConvertInstantProductOffer::new(
            Arc::new(FakeInstantProductOfferRepository {
                store: store.clone(),
            }),
            Arc::new(InMemoryProductRepository {
                db: commerce_db.clone(),
            }),
            Arc::new(InMemoryStoreTeamMemberRepository { db: commerce_db }),
            Arc::new(TestClock::new(t0())),
        );

        let product_id = uc.execute(offer.id, sender).await.unwrap();

        assert_eq!(
            store.lock().unwrap().instant_product_offers[0].saved_product_id,
            Some(product_id)
        );
    }

    #[tokio::test]
    async fn converting_twice_is_idempotent() {
        let store_id = StoreId::generate();
        let sender = UserId::generate();
        let (store, offer) = seeded(store_id, sender);
        let commerce_db = Arc::new(Mutex::new(CommerceDb {
            team_members: vec![StoreTeamMember::new(
                store_id,
                sender,
                TeamRole::Owner,
                t0(),
            )],
            ..Default::default()
        }));
        let uc = ConvertInstantProductOffer::new(
            Arc::new(FakeInstantProductOfferRepository {
                store: store.clone(),
            }),
            Arc::new(InMemoryProductRepository {
                db: commerce_db.clone(),
            }),
            Arc::new(InMemoryStoreTeamMemberRepository {
                db: commerce_db.clone(),
            }),
            Arc::new(TestClock::new(t0())),
        );

        let first = uc.execute(offer.id, sender).await.unwrap();
        let second = uc.execute(offer.id, sender).await.unwrap();

        assert_eq!(first, second);
        assert_eq!(commerce_db.lock().unwrap().products.len(), 1);
    }

    #[tokio::test]
    async fn a_non_team_member_is_rejected() {
        let store_id = StoreId::generate();
        let sender = UserId::generate();
        let stranger = UserId::generate();
        let (store, offer) = seeded(store_id, sender);
        let commerce_db = Arc::new(Mutex::new(CommerceDb::default()));
        let uc = ConvertInstantProductOffer::new(
            Arc::new(FakeInstantProductOfferRepository { store }),
            Arc::new(InMemoryProductRepository {
                db: commerce_db.clone(),
            }),
            Arc::new(InMemoryStoreTeamMemberRepository { db: commerce_db }),
            Arc::new(TestClock::new(t0())),
        );

        let err = uc.execute(offer.id, stranger).await.unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAuthorizedForStore)
        ));
    }
}

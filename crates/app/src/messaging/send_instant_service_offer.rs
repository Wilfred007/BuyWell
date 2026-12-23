//! [`SendInstantServiceOffer`]: send a one-off service offer into a chat
//! conversation on behalf of a store. Mirrors
//! [`crate::messaging::send_instant_product_offer::SendInstantProductOffer`].

use std::sync::Arc;

use chrono::Duration;
use kudicall_common::{Clock, ConversationId, InstantServiceOfferId, Money, StoreId, UserId};
use kudicall_domain::commerce::{Price, StoreTeamMemberRepository};
use kudicall_domain::messaging::{
    ConversationRepository, InstantServiceOffer, InstantServiceOfferRepository,
};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Input for sending an instant-service offer.
#[derive(Debug)]
pub struct SendInstantServiceOfferCommand {
    /// The team member sending the offer.
    pub sender_id: UserId,
    /// The conversation to send it into. The sender must already be a
    /// participant.
    pub conversation_id: ConversationId,
    /// The store the offer is made on behalf of. The sender must be a
    /// member of its team.
    pub store_id: StoreId,
    /// The offered service's name.
    pub service_name: String,
    /// Optional longer description.
    pub description: Option<String>,
    /// The offered price.
    pub price: Money,
    /// How long the offer stays open. Defaults to 24 hours, matching
    /// legacy.
    pub expires_in_hours: Option<i64>,
}

/// Sends an instant-service offer.
pub struct SendInstantServiceOffer {
    offers: Arc<dyn InstantServiceOfferRepository>,
    conversations: Arc<dyn ConversationRepository>,
    team_members: Arc<dyn StoreTeamMemberRepository>,
    realtime: Arc<dyn RealtimePublisher>,
    clock: Arc<dyn Clock>,
}

impl SendInstantServiceOffer {
    /// Build the use case.
    pub fn new(
        offers: Arc<dyn InstantServiceOfferRepository>,
        conversations: Arc<dyn ConversationRepository>,
        team_members: Arc<dyn StoreTeamMemberRepository>,
        realtime: Arc<dyn RealtimePublisher>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            offers,
            conversations,
            team_members,
            realtime,
            clock,
        }
    }

    /// # Errors
    /// - [`DomainError::ConversationNotFound`] if the sender is not a
    ///   participant of `cmd.conversation_id`.
    /// - [`DomainError::NotAuthorizedForStore`] if the sender is not a
    ///   member of `cmd.store_id`'s team.
    /// - [`DomainError::NonPositivePrice`] if `cmd.price` is zero or
    ///   negative.
    /// - [`DomainError::InvalidInstantOfferName`] if `cmd.service_name` is
    ///   empty or too long.
    pub async fn execute(
        &self,
        cmd: SendInstantServiceOfferCommand,
    ) -> Result<InstantServiceOffer, UseCaseError> {
        let is_participant = self
            .conversations
            .is_participant(cmd.conversation_id, cmd.sender_id)
            .await?;
        if !is_participant {
            return Err(DomainError::ConversationNotFound.into());
        }

        let membership = self.team_members.find(cmd.store_id, cmd.sender_id).await?;
        if membership.is_none() {
            return Err(DomainError::NotAuthorizedForStore.into());
        }

        let price = Price::new(cmd.price)?;
        let now = self.clock.now();
        let expires_at = now + Duration::hours(cmd.expires_in_hours.unwrap_or(24));

        let offer = InstantServiceOffer::new(
            InstantServiceOfferId::generate(),
            cmd.conversation_id,
            cmd.store_id,
            cmd.sender_id,
            cmd.service_name,
            cmd.description,
            price,
            expires_at,
            now,
        )?;
        self.offers.create(&offer).await?;

        let participants = self
            .conversations
            .list_participants(cmd.conversation_id)
            .await?;
        for participant in participants
            .into_iter()
            .filter(|p| p.user_id != cmd.sender_id)
        {
            if let Err(e) = self
                .realtime
                .publish(
                    participant.user_id,
                    RealtimeEvent::InstantServiceOffered {
                        offer_id: offer.id,
                        conversation_id: offer.conversation_id,
                        sender_id: offer.created_by_user_id,
                        service_name: offer.service_name.clone(),
                        price: offer.price.money(),
                        expires_at: offer.expires_at,
                    },
                )
                .await
            {
                tracing::warn!("failed to publish InstantServiceOffered event: {e}");
            }
        }

        Ok(offer)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_common::{Currency, TestClock};
    use kudicall_domain::commerce::{StoreTeamMember, TeamRole};
    use kudicall_domain::messaging::ConversationParticipant as Participant;
    use rust_decimal::dec;

    use super::*;
    use crate::commerce::testing::{Db as CommerceDb, InMemoryStoreTeamMemberRepository};
    use crate::messaging::testing::{
        FakeConversationRepository, FakeInstantServiceOfferRepository, FakeRealtimePublisher,
        SharedStore, Store,
    };

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    #[allow(clippy::type_complexity)]
    fn build(
        conversation_participants: Vec<(ConversationId, UserId)>,
        team_members: Vec<StoreTeamMember>,
    ) -> (
        SendInstantServiceOffer,
        SharedStore,
        Arc<FakeRealtimePublisher>,
    ) {
        let store: SharedStore = Arc::new(Mutex::new(Store {
            participants: conversation_participants
                .into_iter()
                .map(|(conversation_id, user_id)| Participant::new(conversation_id, user_id, t0()))
                .collect(),
            ..Default::default()
        }));
        let commerce_db = Arc::new(Mutex::new(CommerceDb {
            team_members,
            ..Default::default()
        }));
        let realtime = Arc::new(FakeRealtimePublisher::default());
        let uc = SendInstantServiceOffer::new(
            Arc::new(FakeInstantServiceOfferRepository {
                store: store.clone(),
            }),
            Arc::new(FakeConversationRepository {
                store: store.clone(),
            }),
            Arc::new(InMemoryStoreTeamMemberRepository { db: commerce_db }),
            realtime.clone(),
            Arc::new(TestClock::new(t0())),
        );
        (uc, store, realtime)
    }

    fn command(
        conversation_id: ConversationId,
        store_id: StoreId,
        sender_id: UserId,
    ) -> SendInstantServiceOfferCommand {
        SendInstantServiceOfferCommand {
            sender_id,
            conversation_id,
            store_id,
            service_name: "Hair styling".to_string(),
            description: None,
            price: Money::new(dec!(3500.00), Currency::Ngn).unwrap(),
            expires_in_hours: None,
        }
    }

    #[tokio::test]
    async fn sends_a_pending_offer_and_notifies_the_other_participant() {
        let conversation_id = ConversationId::generate();
        let store_id = StoreId::generate();
        let sender = UserId::generate();
        let recipient = UserId::generate();
        let (uc, store, realtime) = build(
            vec![(conversation_id, sender), (conversation_id, recipient)],
            vec![StoreTeamMember::new(
                store_id,
                sender,
                TeamRole::Owner,
                t0(),
            )],
        );

        let offer = uc
            .execute(command(conversation_id, store_id, sender))
            .await
            .unwrap();

        assert_eq!(
            offer.status,
            kudicall_domain::messaging::OfferStatus::Pending
        );
        assert_eq!(store.lock().unwrap().instant_service_offers.len(), 1);
        let published = realtime.published.lock().unwrap();
        assert_eq!(published.len(), 1);
        assert_eq!(published[0].0, recipient);
    }

    #[tokio::test]
    async fn rejects_a_sender_who_is_not_a_store_team_member() {
        let conversation_id = ConversationId::generate();
        let store_id = StoreId::generate();
        let sender = UserId::generate();
        let (uc, _store, _realtime) = build(vec![(conversation_id, sender)], vec![]);

        let err = uc
            .execute(command(conversation_id, store_id, sender))
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::NotAuthorizedForStore)
        ));
    }
}

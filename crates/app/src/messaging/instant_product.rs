//! Use cases for call-presented instant-product offers.

use std::sync::Arc;

use kudicall_common::{
    CallId, CallInstantProductOfferId, Clock, MessageId, ProductId, StoreId, UserId,
};
use kudicall_domain::calls::port::CallRepository;
use kudicall_domain::commerce::{ProductRepository, StoreTeamMemberRepository};
use kudicall_domain::messaging::{
    CallInstantProductOffer, CallInstantProductOfferRepository, InstantProductContext,
    InstantProductOfferStatus,
};
use kudicall_domain::DomainError;

use crate::calls::participant_access::{
    ensure_channel_is_live, includes_user, resolve_authorized_channel,
};
use crate::error::UseCaseError;

/// Input for presenting one catalog product during a call.
pub struct SendCallInstantProductCommand {
    /// Authenticated sender.
    pub actor: UserId,
    /// Call UUID or signaling channel id.
    pub call: String,
    /// Intended recipient, who must participate in the call.
    pub recipient_id: UserId,
    /// Existing catalog product to present.
    pub product_id: ProductId,
}

/// Present a catalog product during a live call.
pub struct SendCallInstantProduct {
    calls: Arc<dyn CallRepository>,
    products: Arc<dyn ProductRepository>,
    team: Arc<dyn StoreTeamMemberRepository>,
    offers: Arc<dyn CallInstantProductOfferRepository>,
    clock: Arc<dyn Clock>,
}

impl SendCallInstantProduct {
    /// Build the use case from its ports.
    pub fn new(
        calls: Arc<dyn CallRepository>,
        products: Arc<dyn ProductRepository>,
        team: Arc<dyn StoreTeamMemberRepository>,
        offers: Arc<dyn CallInstantProductOfferRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            calls,
            products,
            team,
            offers,
            clock,
        }
    }

    /// Validate call/product authorization and persist a pending offer.
    pub async fn execute(
        &self,
        command: SendCallInstantProductCommand,
    ) -> Result<CallInstantProductOffer, UseCaseError> {
        let (_channel, calls) =
            resolve_authorized_channel(self.calls.as_ref(), &command.call, command.actor).await?;
        ensure_channel_is_live(&calls)?;
        if !calls
            .iter()
            .any(|call| includes_user(call, command.recipient_id))
        {
            return Err(UseCaseError::NotACallParticipant);
        }
        let product = self
            .products
            .find_by_id(command.product_id)
            .await?
            .ok_or(DomainError::ProductNotFound)?;
        if !product.is_active {
            return Err(DomainError::ProductInactive.into());
        }
        if self
            .team
            .find(product.store_id, command.actor)
            .await?
            .is_none()
        {
            return Err(DomainError::NotAuthorizedForStore.into());
        }
        let call_id = calls
            .iter()
            .find(|call| includes_user(call, command.actor))
            .map(|call| call.id)
            .ok_or(DomainError::CallNotFound)?;
        let offer = CallInstantProductOffer::new(
            CallInstantProductOfferId::generate(),
            MessageId::generate(),
            InstantProductContext::Call(call_id),
            product.store_id,
            product.id,
            command.actor,
            command.recipient_id,
            self.clock.now(),
        )?;
        self.offers.create(&offer).await?;
        Ok(offer)
    }
}

/// Read one offer when the actor is its sender or recipient.
pub struct GetCallInstantProductOffer {
    offers: Arc<dyn CallInstantProductOfferRepository>,
}

impl GetCallInstantProductOffer {
    /// Build the use case.
    pub fn new(offers: Arc<dyn CallInstantProductOfferRepository>) -> Self {
        Self { offers }
    }

    /// Return the authorized offer.
    pub async fn execute(
        &self,
        actor: UserId,
        message_id: MessageId,
    ) -> Result<CallInstantProductOffer, UseCaseError> {
        let offer = self
            .offers
            .find_by_message_id(message_id)
            .await?
            .ok_or(DomainError::CallInstantProductOfferNotFound)?;
        if actor != offer.sender_id && actor != offer.recipient_id {
            return Err(UseCaseError::NotACallParticipant);
        }
        Ok(offer)
    }
}

/// Atomically record an instant-product recipient response.
pub struct RespondToCallInstantProductOffer {
    offers: Arc<dyn CallInstantProductOfferRepository>,
    clock: Arc<dyn Clock>,
}

impl RespondToCallInstantProductOffer {
    /// Build the use case.
    pub fn new(offers: Arc<dyn CallInstantProductOfferRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { offers, clock }
    }

    /// Record the recipient's first accept/decline decision.
    pub async fn execute(
        &self,
        actor: UserId,
        message_id: MessageId,
        response: InstantProductOfferStatus,
        note: Option<String>,
    ) -> Result<CallInstantProductOffer, UseCaseError> {
        Ok(self
            .offers
            .respond(message_id, actor, response, note, self.clock.now())
            .await?)
    }
}

/// Extract the call id from an offer context.
pub fn offer_call_id(offer: &CallInstantProductOffer) -> Option<CallId> {
    match offer.context {
        InstantProductContext::Call(id) => Some(id),
        InstantProductContext::Conversation(_) => None,
    }
}

/// Extract the offer's store id for edge-layer response conversion.
pub fn offer_store_id(offer: &CallInstantProductOffer) -> StoreId {
    offer.store_id
}

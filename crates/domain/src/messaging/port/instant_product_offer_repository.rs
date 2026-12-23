//! The [`InstantProductOfferRepository`] port: persistence for instant
//! product offers sent in chat.

use kudicall_common::{InstantProductOfferId, UserId};

use crate::error::DomainError;
use crate::messaging::entity::InstantProductOffer;

/// Instant-product-offer persistence.
#[async_trait::async_trait]
pub trait InstantProductOfferRepository: Send + Sync {
    /// Persist a freshly sent offer.
    async fn create(&self, offer: &InstantProductOffer) -> Result<(), DomainError>;

    /// Find an offer by id, with no ownership scoping. Used by store-team
    /// actions (convert/mark-converted), which authorize via store
    /// membership rather than conversation participation.
    async fn find_by_id(
        &self,
        id: InstantProductOfferId,
    ) -> Result<Option<InstantProductOffer>, DomainError>;

    /// Scoped by both `id` and `user_id`, where `user_id` must be a
    /// participant of the offer's conversation. Used by reads and
    /// responses. A non-participant and a nonexistent id are
    /// indistinguishable.
    async fn find_for_participant(
        &self,
        id: InstantProductOfferId,
        user_id: UserId,
    ) -> Result<Option<InstantProductOffer>, DomainError>;

    /// Persist an offer's current mutable state after a response or
    /// conversion.
    async fn save(&self, offer: &InstantProductOffer) -> Result<(), DomainError>;
}

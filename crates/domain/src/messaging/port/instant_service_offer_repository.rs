//! The [`InstantServiceOfferRepository`] port: persistence for instant
//! service offers sent in chat.

use kudicall_common::{InstantServiceOfferId, UserId};

use crate::error::DomainError;
use crate::messaging::entity::InstantServiceOffer;

/// Instant-service-offer persistence.
#[async_trait::async_trait]
pub trait InstantServiceOfferRepository: Send + Sync {
    /// Persist a freshly sent offer.
    async fn create(&self, offer: &InstantServiceOffer) -> Result<(), DomainError>;

    /// Scoped by both `id` and `user_id`, where `user_id` must be a
    /// participant of the offer's conversation. A non-participant and a
    /// nonexistent id are indistinguishable.
    async fn find_for_participant(
        &self,
        id: InstantServiceOfferId,
        user_id: UserId,
    ) -> Result<Option<InstantServiceOffer>, DomainError>;

    /// Persist an offer's current mutable state after a response.
    async fn save(&self, offer: &InstantServiceOffer) -> Result<(), DomainError>;
}

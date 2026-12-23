//! The [`CallInstantProductOfferRepository`] port.

use chrono::{DateTime, Utc};
use kudicall_common::{MessageId, UserId};

use crate::error::DomainError;
use crate::messaging::{CallInstantProductOffer, InstantProductOfferStatus};

/// Atomic persistence for context-neutral instant-product offers.
#[async_trait::async_trait]
pub trait CallInstantProductOfferRepository: Send + Sync {
    /// Insert a newly-created pending offer.
    async fn create(&self, offer: &CallInstantProductOffer) -> Result<(), DomainError>;

    /// Find an offer by its client-facing message handle.
    async fn find_by_message_id(
        &self,
        message_id: MessageId,
    ) -> Result<Option<CallInstantProductOffer>, DomainError>;

    /// Atomically record the recipient's first response and return the updated
    /// offer. A non-recipient, absent, or already-terminal offer is reported
    /// as its structured domain error.
    async fn respond(
        &self,
        message_id: MessageId,
        actor: UserId,
        response: InstantProductOfferStatus,
        note: Option<String>,
        now: DateTime<Utc>,
    ) -> Result<CallInstantProductOffer, DomainError>;
}

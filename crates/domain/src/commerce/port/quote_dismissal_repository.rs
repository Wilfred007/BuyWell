//! Customer-owned expiration of negotiated service quotes.

use crate::error::DomainError;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{ServiceQuoteId, StoreId, UserId};

/// Expires a quote without deleting its identity, price or submission history.
#[async_trait]
pub trait QuoteDismissalRepository: Send + Sync {
    /// Atomically expire only a quote addressed to `customer`, returning its store.
    /// Repeated dismissal succeeds and must never extend the expiry. Unknown or
    /// foreign quotes return the same [`DomainError::NotAuthorizedForStore`] to
    /// avoid exposing another customer's quote identity.
    async fn dismiss(
        &self,
        customer: UserId,
        quote_id: ServiceQuoteId,
        now: DateTime<Utc>,
    ) -> Result<StoreId, DomainError>;
}

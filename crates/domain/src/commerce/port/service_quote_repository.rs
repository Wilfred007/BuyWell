//! The [`ServiceQuoteRepository`] port: persistence for vendor price quotes.

use chrono::{DateTime, Utc};
use kudicall_common::UserId;

use crate::commerce::entity::ServiceQuote;
use crate::error::DomainError;

/// Persistence for [`ServiceQuote`]s.
///
/// There is exactly one row per `(service_id, customer_user_id)` pair — see
/// [`ServiceQuote`]'s own doc comment. A resubmission for the same pair is a
/// price/expiry replacement in place, not a new row.
#[async_trait::async_trait]
pub trait ServiceQuoteRepository: Send + Sync {
    /// Insert a fresh quote for `(quote.service_id, quote.customer_user_id)`,
    /// or, if one already exists, replace its price and expiry in place —
    /// matches legacy's `ON CONFLICT (cart_item_id, customer_id, store_id) DO
    /// UPDATE` semantics, keyed on the new schema's pair instead. The
    /// existing row's `id` and `created_at` are preserved on an update;
    /// `quote.id`/`quote.created_at` are only used when inserting a fresh
    /// row.
    async fn upsert(&self, quote: &ServiceQuote) -> Result<ServiceQuote, DomainError>;

    /// List every quote addressed to `customer_user_id` that is still active
    /// at `now` (see [`ServiceQuote::is_active`]), most-recently-updated
    /// first.
    async fn list_active_for_customer(
        &self,
        customer_user_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<Vec<ServiceQuote>, DomainError>;
}

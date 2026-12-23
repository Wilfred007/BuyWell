//! A vendor's price quote on a service, offered to one customer.

use chrono::{DateTime, Utc};
use kudicall_common::{ServiceId, ServiceQuoteId, StoreId, UserId};

use crate::commerce::value_object::Price;

/// One vendor's proposed price for a service, addressed to one customer.
///
/// There is no persisted "cart item" in this schema for a quote to attach
/// to — a cart is an unaddressed wish list (see [`super::CartItem`]'s own
/// doc comment) that does not even carry services. A quote is instead keyed
/// by `(service_id, customer_user_id)`: one active price per customer per
/// service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceQuote {
    /// This quote's identifier.
    pub id: ServiceQuoteId,
    /// The quoted service.
    pub service_id: ServiceId,
    /// The store offering the service (denormalised from the service for
    /// cheap ownership checks without a join).
    pub store_id: StoreId,
    /// The vendor who proposed this price.
    pub vendor_user_id: UserId,
    /// The customer this quote is addressed to.
    pub customer_user_id: UserId,
    /// The proposed price.
    pub quoted_price: Price,
    /// When this quote stops being active. A fresh submission for the same
    /// `(service_id, customer_user_id)` replaces the price and resets this.
    pub expires_at: DateTime<Utc>,
    /// When this quote was first created.
    pub created_at: DateTime<Utc>,
    /// When this quote was last updated (created, or re-quoted).
    pub updated_at: DateTime<Utc>,
}

impl ServiceQuote {
    /// Quote duration from submission — matches the legacy flow's window.
    pub const VALIDITY: chrono::Duration = chrono::Duration::hours(24);

    /// Build a fresh quote, valid for [`Self::VALIDITY`] from `now`.
    pub fn new(
        id: ServiceQuoteId,
        service_id: ServiceId,
        store_id: StoreId,
        vendor_user_id: UserId,
        customer_user_id: UserId,
        quoted_price: Price,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            service_id,
            store_id,
            vendor_user_id,
            customer_user_id,
            quoted_price,
            expires_at: now + Self::VALIDITY,
            created_at: now,
            updated_at: now,
        }
    }

    /// Whether this quote is still active at `now`.
    pub fn is_active(&self, now: DateTime<Utc>) -> bool {
        self.expires_at > now
    }
}

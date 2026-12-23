//! Identifier for a vendor's price quote on a service.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for a service quote.
    ServiceQuoteId
}

//! The [`OrderItemId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for a single line item within an order.
    OrderItemId
}

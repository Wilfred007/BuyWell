//! The [`OrderId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for a marketplace order.
    OrderId
}

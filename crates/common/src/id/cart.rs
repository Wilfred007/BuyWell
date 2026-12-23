//! The [`CartId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for a buyer's cart.
    CartId
}

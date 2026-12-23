//! The [`StoreId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for a store (a seller's storefront).
    StoreId
}

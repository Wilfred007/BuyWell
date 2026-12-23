//! The [`ProductId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for a product listed by a store.
    ProductId
}

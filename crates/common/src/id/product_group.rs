//! The [`ProductGroupId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for one store's custom product group.
    ProductGroupId
}

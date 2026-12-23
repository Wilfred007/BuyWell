//! The [`StoreCategoryId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for a shared store-taxonomy category (a store's
    /// business type, e.g. "Restaurant", "Pharmacy").
    StoreCategoryId
}

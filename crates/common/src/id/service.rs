//! Identifiers for service listings and catalog categories.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for a service listed by a store.
    ServiceId
}

newtype_id! {
    /// Unique identifier for a shared catalog category.
    CatalogCategoryId
}

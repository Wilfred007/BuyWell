//! The [`FavouriteId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for one favourite: an account's bookmark of a user or store.
    FavouriteId
}

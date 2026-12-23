//! The [`AddressId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for a user's saved delivery address.
    AddressId
}

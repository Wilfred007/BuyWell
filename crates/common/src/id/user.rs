//! The [`UserId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for a user (customer or vendor).
    UserId
}

//! The [`StoreReviewId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for one user's review of one store.
    StoreReviewId
}

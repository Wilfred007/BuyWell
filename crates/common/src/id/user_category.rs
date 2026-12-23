//! The [`UserCategoryId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for one user's private personal category.
    UserCategoryId
}

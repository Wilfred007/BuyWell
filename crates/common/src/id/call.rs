//! The [`CallId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for a call.
    CallId
}

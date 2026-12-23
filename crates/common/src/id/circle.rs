//! The [`CircleId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for a contact circle (product-facing name: "group").
    CircleId
}

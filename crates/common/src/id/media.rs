//! The [`MediaId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for an uploaded media object.
    MediaId
}

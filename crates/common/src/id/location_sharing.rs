//! The [`LocationSharingSessionId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for a location-sharing session between two users.
    LocationSharingSessionId
}

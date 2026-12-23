//! The [`DeviceTokenId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for a registered push-notification device.
    DeviceTokenId
}

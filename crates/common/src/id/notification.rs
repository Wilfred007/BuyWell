//! The [`NotificationId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for an in-app notification feed entry.
    NotificationId
}

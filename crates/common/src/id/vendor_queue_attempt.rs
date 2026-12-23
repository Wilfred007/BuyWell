//! The [`VendorQueueAttemptId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for one vendor's ring attempt within a
    /// RoutingSession's candidate queue.
    VendorQueueAttemptId
}

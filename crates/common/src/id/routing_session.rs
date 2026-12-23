//! The [`RoutingSessionId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for a routing session — the sequential/batch vendor
    /// dispatch a category or keyword call goes through when the caller
    /// previewed candidates first (`POST /v1/calls/batch-candidates`).
    RoutingSessionId
}

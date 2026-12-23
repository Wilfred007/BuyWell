//! Identifiers for keyword/category chat requests sent before a
//! conversation exists.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for a chat request (a customer broadcasting to N
    /// candidate vendors before any of them has accepted).
    ChatRequestId
}

newtype_id! {
    /// Unique identifier for one notified target store on a chat request.
    ChatRequestTargetId
}

newtype_id! {
    /// Unique identifier for a pre-conversation message on a chat request.
    ChatRequestMessageId
}

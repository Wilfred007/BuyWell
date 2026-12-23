//! Identifiers for instant product/service offers sent in chat.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for an instant-product offer sent in a conversation.
    InstantProductOfferId
}

newtype_id! {
    /// Unique identifier for an instant-service offer sent in a conversation.
    InstantServiceOfferId
}

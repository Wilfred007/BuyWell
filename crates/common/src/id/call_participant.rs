//! The [`CallParticipantId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for one user's presence in a call channel.
    CallParticipantId
}

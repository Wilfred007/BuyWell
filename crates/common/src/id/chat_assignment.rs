//! The [`ChatAssignmentId`] newtype.

use crate::id::macros::newtype_id;

newtype_id! {
    /// Unique identifier for a conversation's assignment to a team member.
    ChatAssignmentId
}

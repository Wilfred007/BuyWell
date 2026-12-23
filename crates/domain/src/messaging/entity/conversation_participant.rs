//! The [`ConversationParticipant`] entity.

use chrono::{DateTime, Utc};
use kudicall_common::{ConversationId, UserId};

/// One user's membership in one conversation. No role — any current
/// participant may add another to a group they're in (see spec §2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationParticipant {
    /// The conversation this membership belongs to.
    pub conversation_id: ConversationId,
    /// The member.
    pub user_id: UserId,
    /// When they joined.
    pub joined_at: DateTime<Utc>,
}

impl ConversationParticipant {
    /// Build a participant record. `joined_at` comes from the caller's
    /// injected `Clock`.
    pub fn new(conversation_id: ConversationId, user_id: UserId, joined_at: DateTime<Utc>) -> Self {
        Self {
            conversation_id,
            user_id,
            joined_at,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn new_builds_the_given_fields() {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let conversation_id = ConversationId::generate();
        let user_id = UserId::generate();
        let p = ConversationParticipant::new(conversation_id, user_id, now);
        assert_eq!(p.conversation_id, conversation_id);
        assert_eq!(p.user_id, user_id);
        assert_eq!(p.joined_at, now);
    }
}

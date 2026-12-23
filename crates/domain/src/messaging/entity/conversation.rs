//! The [`Conversation`] entity, its [`ConversationKind`], and the
//! participant-count invariants (P12-03).

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use kudicall_common::{ConversationId, StoreId, UserId};

use crate::error::DomainError;
use crate::messaging::value_object::ConversationName;

use super::ConversationParticipant;

/// A conversation's shape: exactly two fixed participants, or a named group
/// that can grow.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConversationKind {
    /// Exactly two participants, fixed at creation.
    Direct,
    /// A named conversation with two or more participants, which may grow.
    Group,
}

impl ConversationKind {
    /// The stable text form persisted in the `kind` column.
    pub fn as_str(&self) -> &'static str {
        match self {
            ConversationKind::Direct => "direct",
            ConversationKind::Group => "group",
        }
    }

    /// Parse the persisted text form. Unknown text → `None`.
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "direct" => Some(ConversationKind::Direct),
            "group" => Some(ConversationKind::Group),
            _ => None,
        }
    }
}

/// A direct (1:1) or group conversation. Participants live in the sibling
/// [`ConversationParticipant`] entity, not embedded here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversation {
    /// Unique identifier.
    pub id: ConversationId,
    /// Direct or group.
    pub kind: ConversationKind,
    /// Display name — always `Some` for `Group`, always `None` for `Direct`.
    pub name: Option<ConversationName>,
    /// The user who created this conversation.
    pub creator_id: UserId,
    /// The store this conversation belongs to, if it originated from a
    /// keyword/category chat request being accepted. `None` for an
    /// ordinary user-to-user direct or group conversation.
    pub store_id: Option<StoreId>,
    /// When the conversation was created.
    pub created_at: DateTime<Utc>,
    /// When the conversation was last updated.
    pub updated_at: DateTime<Utc>,
}

impl Conversation {
    /// The maximum number of participants a group conversation may hold. A
    /// real cap exists so a runaway request can't create an unbounded
    /// participant list; the exact value is a product knob, not an
    /// engineering one — mirrors `ContactCircle::DEFAULT_MAX_MEMBERS`.
    pub const MAX_GROUP_PARTICIPANTS: usize = 256;

    /// Build a fresh direct conversation between two distinct users.
    ///
    /// # Errors
    /// [`DomainError::InvalidParticipants`] if `user_a == user_b`.
    pub fn create_direct(
        id: ConversationId,
        user_a: UserId,
        user_b: UserId,
        now: DateTime<Utc>,
    ) -> Result<(Self, [ConversationParticipant; 2]), DomainError> {
        if user_a == user_b {
            return Err(DomainError::InvalidParticipants);
        }
        let conversation = Self {
            id,
            kind: ConversationKind::Direct,
            name: None,
            creator_id: user_a,
            store_id: None,
            created_at: now,
            updated_at: now,
        };
        let participants = [
            ConversationParticipant::new(id, user_a, now),
            ConversationParticipant::new(id, user_b, now),
        ];
        Ok((conversation, participants))
    }

    /// Build a fresh group conversation. `participant_ids` is the *other*
    /// members to invite — `creator_id` is not repeated in it and is added
    /// to the participant set automatically. `participant_ids` is deduped
    /// against itself and against `creator_id` (a caller-supplied duplicate,
    /// or the creator's own id, is silently absorbed, not an error).
    ///
    /// # Errors
    /// - [`DomainError::InvalidParticipants`] if `participant_ids` is empty after dedup.
    /// - [`DomainError::GroupCapacityExceeded`] if the resulting set exceeds `MAX_GROUP_PARTICIPANTS`.
    pub fn create_group(
        id: ConversationId,
        creator_id: UserId,
        name: ConversationName,
        participant_ids: Vec<UserId>,
        now: DateTime<Utc>,
    ) -> Result<(Self, Vec<ConversationParticipant>), DomainError> {
        let mut ids: HashSet<UserId> = participant_ids.into_iter().collect();
        ids.remove(&creator_id);

        if ids.is_empty() {
            return Err(DomainError::InvalidParticipants);
        }
        if ids.len() + 1 > Self::MAX_GROUP_PARTICIPANTS {
            return Err(DomainError::GroupCapacityExceeded);
        }

        let conversation = Self {
            id,
            kind: ConversationKind::Group,
            name: Some(name),
            creator_id,
            store_id: None,
            created_at: now,
            updated_at: now,
        };
        let mut participants = vec![ConversationParticipant::new(id, creator_id, now)];
        participants.extend(
            ids.into_iter()
                .map(|uid| ConversationParticipant::new(id, uid, now)),
        );
        Ok((conversation, participants))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;
    use proptest::prelude::*;

    fn t0() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    #[test]
    fn conversation_kind_round_trips_through_text() {
        for k in [ConversationKind::Direct, ConversationKind::Group] {
            assert_eq!(ConversationKind::parse(k.as_str()), Some(k));
        }
        assert_eq!(ConversationKind::parse("???"), None);
    }

    #[test]
    fn create_direct_rejects_the_same_user_twice() {
        let user = UserId::generate();
        let err =
            Conversation::create_direct(ConversationId::generate(), user, user, t0()).unwrap_err();
        assert_eq!(err, DomainError::InvalidParticipants);
    }

    #[test]
    fn create_direct_returns_exactly_two_participants_for_distinct_users() {
        let a = UserId::generate();
        let b = UserId::generate();
        let (conversation, participants) =
            Conversation::create_direct(ConversationId::generate(), a, b, t0()).unwrap();
        assert_eq!(conversation.kind, ConversationKind::Direct);
        assert!(conversation.name.is_none());
        assert_eq!(participants.len(), 2);
        assert!(participants.iter().any(|p| p.user_id == a));
        assert!(participants.iter().any(|p| p.user_id == b));
    }

    #[test]
    fn create_group_rejects_an_empty_participant_list() {
        let creator = UserId::generate();
        let err = Conversation::create_group(
            ConversationId::generate(),
            creator,
            ConversationName::parse("Test").unwrap(),
            vec![],
            t0(),
        )
        .unwrap_err();
        assert_eq!(err, DomainError::InvalidParticipants);
    }

    #[test]
    fn create_group_absorbs_the_creators_own_id_if_supplied() {
        let creator = UserId::generate();
        let other = UserId::generate();
        let (_, participants) = Conversation::create_group(
            ConversationId::generate(),
            creator,
            ConversationName::parse("Test").unwrap(),
            vec![creator, other],
            t0(),
        )
        .unwrap();
        // creator + other, deduped — not creator twice.
        assert_eq!(participants.len(), 2);
    }

    #[test]
    fn create_group_succeeds_with_the_minimum_of_one_other_participant() {
        let creator = UserId::generate();
        let other = UserId::generate();
        let (_, participants) = Conversation::create_group(
            ConversationId::generate(),
            creator,
            ConversationName::parse("Test").unwrap(),
            vec![other],
            t0(),
        )
        .unwrap();
        assert_eq!(participants.len(), 2);
    }

    #[test]
    fn create_group_rejects_over_capacity() {
        let creator = UserId::generate();
        let others: Vec<UserId> = (0..Conversation::MAX_GROUP_PARTICIPANTS)
            .map(|_| UserId::generate())
            .collect();
        let err = Conversation::create_group(
            ConversationId::generate(),
            creator,
            ConversationName::parse("Test").unwrap(),
            others,
            t0(),
        )
        .unwrap_err();
        assert_eq!(err, DomainError::GroupCapacityExceeded);
    }

    #[test]
    fn create_group_accepts_exactly_at_capacity() {
        let creator = UserId::generate();
        let others: Vec<UserId> = (0..Conversation::MAX_GROUP_PARTICIPANTS - 1)
            .map(|_| UserId::generate())
            .collect();
        let (_, participants) = Conversation::create_group(
            ConversationId::generate(),
            creator,
            ConversationName::parse("Test").unwrap(),
            others,
            t0(),
        )
        .unwrap();
        assert_eq!(participants.len(), Conversation::MAX_GROUP_PARTICIPANTS);
    }

    proptest! {
        #[test]
        fn create_direct_succeeds_iff_users_differ(same in any::<bool>()) {
            let a = UserId::generate();
            let b = if same { a } else { UserId::generate() };
            let result = Conversation::create_direct(ConversationId::generate(), a, b, t0());
            if same {
                prop_assert_eq!(result.unwrap_err(), DomainError::InvalidParticipants);
            } else {
                prop_assert!(result.is_ok());
            }
        }

        #[test]
        fn create_group_capacity_check_is_exact(count in 0usize..300) {
            let creator = UserId::generate();
            let others: Vec<UserId> = (0..count).map(|_| UserId::generate()).collect();
            let result = Conversation::create_group(
                ConversationId::generate(),
                creator,
                ConversationName::parse("Test").unwrap(),
                others,
                t0(),
            );
            let total = count + 1; // deduped others (all distinct here) + creator
            if count == 0 {
                prop_assert_eq!(result.unwrap_err(), DomainError::InvalidParticipants);
            } else if total > Conversation::MAX_GROUP_PARTICIPANTS {
                prop_assert_eq!(result.unwrap_err(), DomainError::GroupCapacityExceeded);
            } else {
                prop_assert!(result.is_ok());
            }
        }
    }
}

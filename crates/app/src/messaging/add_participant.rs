//! [`AddParticipant`]: add a registered user to an existing group
//! conversation. Any current participant may add another — no role gate
//! (spec §2).

use std::sync::Arc;

use kudicall_common::{Clock, ConversationId, UserId};
use kudicall_domain::identity::UserRepository;
use kudicall_domain::messaging::{
    Conversation, ConversationKind, ConversationParticipant, ConversationRepository,
};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Input for adding a participant.
#[derive(Debug)]
pub struct AddParticipantCommand {
    /// The conversation to add to.
    pub conversation_id: ConversationId,
    /// The acting user — must already be a participant of `conversation_id`.
    pub actor_id: UserId,
    /// The user to add — must be a real, existing user.
    pub target_user_id: UserId,
}

/// Adds a registered user to an existing group conversation.
pub struct AddParticipant {
    conversations: Arc<dyn ConversationRepository>,
    users: Arc<dyn UserRepository>,
    clock: Arc<dyn Clock>,
}

impl AddParticipant {
    /// Build the use case over the given repositories and clock.
    pub fn new(
        conversations: Arc<dyn ConversationRepository>,
        users: Arc<dyn UserRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            conversations,
            users,
            clock,
        }
    }

    /// # Errors
    /// - `DomainError::ConversationNotFound` if the actor is not a participant of `cmd.conversation_id`.
    /// - `DomainError::InvalidParticipants` if the conversation is `Direct` — its participants are fixed.
    /// - [`UseCaseError::TargetUserNotFound`] if `cmd.target_user_id` does not resolve to a real user.
    /// - `DomainError::GroupCapacityExceeded` if the conversation is already at `MAX_GROUP_PARTICIPANTS`.
    pub async fn execute(&self, cmd: AddParticipantCommand) -> Result<(), UseCaseError> {
        let conversation = self
            .conversations
            .find_for_participant(cmd.conversation_id, cmd.actor_id)
            .await?
            .ok_or(UseCaseError::Domain(DomainError::ConversationNotFound))?;

        if conversation.kind == ConversationKind::Direct {
            return Err(UseCaseError::Domain(DomainError::InvalidParticipants));
        }

        self.users.find_by_id(cmd.target_user_id).await?.ok_or(
            UseCaseError::TargetUserNotFound {
                user_id: cmd.target_user_id,
            },
        )?;

        let count = self
            .conversations
            .list_participants(cmd.conversation_id)
            .await?
            .len();
        if count >= Conversation::MAX_GROUP_PARTICIPANTS {
            return Err(UseCaseError::Domain(DomainError::GroupCapacityExceeded));
        }

        let participant =
            ConversationParticipant::new(cmd.conversation_id, cmd.target_user_id, self.clock.now());
        self.conversations.add_participant(&participant).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_common::TestClock;
    use kudicall_domain::identity::{PhoneNumber, User};
    use kudicall_domain::messaging::ConversationParticipant as Participant;

    use super::*;
    use crate::identity::testing::{FakeUserRepository, Store as IdentityStore};
    use crate::messaging::testing::{FakeConversationRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn build(
        conversation: Conversation,
        existing_participants: Vec<UserId>,
        known_target_users: Vec<UserId>,
    ) -> (AddParticipant, SharedStore) {
        let store: SharedStore = Arc::new(Mutex::new(Store {
            conversations: vec![conversation.clone()],
            participants: existing_participants
                .into_iter()
                .map(|uid| Participant::new(conversation.id, uid, t0()))
                .collect(),
            ..Default::default()
        }));
        let conversations: Arc<dyn ConversationRepository> = Arc::new(FakeConversationRepository {
            store: store.clone(),
        });

        let users_vec = known_target_users
            .into_iter()
            .map(|id| User::register(id, PhoneNumber::parse("+2348012345678").unwrap(), t0()))
            .collect();
        let identity_store = Arc::new(Mutex::new(IdentityStore {
            users: users_vec,
            ..Default::default()
        }));
        let users: Arc<dyn UserRepository> = Arc::new(FakeUserRepository {
            store: identity_store,
        });

        let uc = AddParticipant::new(conversations, users, Arc::new(TestClock::new(t0())));
        (uc, store)
    }

    fn group(id: ConversationId, creator: UserId) -> Conversation {
        Conversation {
            id,
            kind: ConversationKind::Group,
            name: Some(kudicall_domain::messaging::ConversationName::parse("Test").unwrap()),
            creator_id: creator,
            store_id: None,
            created_at: t0(),
            updated_at: t0(),
        }
    }

    #[tokio::test]
    async fn a_participant_can_add_a_new_member() {
        let conversation_id = ConversationId::generate();
        let creator = UserId::generate();
        let target = UserId::generate();
        let (uc, store) = build(group(conversation_id, creator), vec![creator], vec![target]);

        uc.execute(AddParticipantCommand {
            conversation_id,
            actor_id: creator,
            target_user_id: target,
        })
        .await
        .unwrap();

        assert_eq!(store.lock().unwrap().participants.len(), 2);
    }

    #[tokio::test]
    async fn a_non_participant_actor_is_rejected() {
        let conversation_id = ConversationId::generate();
        let creator = UserId::generate();
        let stranger = UserId::generate();
        let target = UserId::generate();
        let (uc, _store) = build(group(conversation_id, creator), vec![creator], vec![target]);

        let err = uc
            .execute(AddParticipantCommand {
                conversation_id,
                actor_id: stranger,
                target_user_id: target,
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ConversationNotFound)
        ));
    }

    #[tokio::test]
    async fn a_direct_conversation_rejects_add_participant() {
        let conversation_id = ConversationId::generate();
        let a = UserId::generate();
        let b = UserId::generate();
        let target = UserId::generate();
        let direct = Conversation {
            id: conversation_id,
            kind: ConversationKind::Direct,
            name: None,
            creator_id: a,
            store_id: None,
            created_at: t0(),
            updated_at: t0(),
        };
        let (uc, _store) = build(direct, vec![a, b], vec![target]);

        let err = uc
            .execute(AddParticipantCommand {
                conversation_id,
                actor_id: a,
                target_user_id: target,
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InvalidParticipants)
        ));
    }

    #[tokio::test]
    async fn rejects_a_nonexistent_target() {
        let conversation_id = ConversationId::generate();
        let creator = UserId::generate();
        let nonexistent = UserId::generate();
        let (uc, _store) = build(group(conversation_id, creator), vec![creator], vec![]);

        let err = uc
            .execute(AddParticipantCommand {
                conversation_id,
                actor_id: creator,
                target_user_id: nonexistent,
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::TargetUserNotFound { user_id } if user_id == nonexistent
        ));
    }

    #[tokio::test]
    async fn rejects_when_already_at_capacity() {
        let conversation_id = ConversationId::generate();
        let creator = UserId::generate();
        let target = UserId::generate();
        let full: Vec<UserId> = (0..Conversation::MAX_GROUP_PARTICIPANTS)
            .map(|i| if i == 0 { creator } else { UserId::generate() })
            .collect();
        let (uc, _store) = build(group(conversation_id, creator), full, vec![target]);

        let err = uc
            .execute(AddParticipantCommand {
                conversation_id,
                actor_id: creator,
                target_user_id: target,
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::GroupCapacityExceeded)
        ));
    }
}

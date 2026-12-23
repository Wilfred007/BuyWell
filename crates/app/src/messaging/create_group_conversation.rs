//! [`CreateGroupConversation`]: start a named group conversation.

use std::sync::Arc;

use kudicall_common::{Clock, ConversationId, UserId};
use kudicall_domain::identity::UserRepository;
use kudicall_domain::messaging::{Conversation, ConversationName, ConversationRepository};

use crate::error::UseCaseError;

/// Input for starting a group conversation.
#[derive(Debug)]
pub struct CreateGroupConversationCommand {
    /// The caller — always the authenticated actor's own id. Becomes the
    /// conversation's creator and first participant.
    pub actor_id: UserId,
    /// The conversation's display name.
    pub name: String,
    /// The *other* members to invite. Must not include `actor_id` — see
    /// `Conversation::create_group`'s doc comment.
    pub participant_ids: Vec<UserId>,
}

/// Starts a new group conversation.
pub struct CreateGroupConversation {
    conversations: Arc<dyn ConversationRepository>,
    users: Arc<dyn UserRepository>,
    clock: Arc<dyn Clock>,
}

impl CreateGroupConversation {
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
    /// - `DomainError::InvalidConversationName` if `cmd.name` is empty or over length.
    /// - [`UseCaseError::TargetUserNotFound`] if any id in `cmd.participant_ids` does not resolve.
    /// - `DomainError::InvalidParticipants` / `GroupCapacityExceeded` per `Conversation::create_group`.
    pub async fn execute(
        &self,
        cmd: CreateGroupConversationCommand,
    ) -> Result<Conversation, UseCaseError> {
        let name = ConversationName::parse(&cmd.name)?;

        for &user_id in &cmd.participant_ids {
            self.users
                .find_by_id(user_id)
                .await?
                .ok_or(UseCaseError::TargetUserNotFound { user_id })?;
        }

        let (conversation, participants) = Conversation::create_group(
            ConversationId::generate(),
            cmd.actor_id,
            name,
            cmd.participant_ids,
            self.clock.now(),
        )?;
        self.conversations
            .create(&conversation, &participants)
            .await?;
        Ok(conversation)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_common::TestClock;
    use kudicall_domain::identity::{PhoneNumber, User};
    use kudicall_domain::DomainError;

    use super::*;
    use crate::identity::testing::{FakeUserRepository, Store as IdentityStore};
    use crate::messaging::testing::{FakeConversationRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn build(known_users: Vec<UserId>) -> (CreateGroupConversation, SharedStore) {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let conversations: Arc<dyn ConversationRepository> = Arc::new(FakeConversationRepository {
            store: store.clone(),
        });

        let users_vec = known_users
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

        let uc = CreateGroupConversation::new(conversations, users, Arc::new(TestClock::new(t0())));
        (uc, store)
    }

    #[tokio::test]
    async fn creates_a_group_with_valid_participants() {
        let creator = UserId::generate();
        let b = UserId::generate();
        let c = UserId::generate();
        let (uc, store) = build(vec![b, c]);

        let conversation = uc
            .execute(CreateGroupConversationCommand {
                actor_id: creator,
                name: "Trip".to_string(),
                participant_ids: vec![b, c],
            })
            .await
            .unwrap();

        assert_eq!(conversation.name.unwrap().as_str(), "Trip");
        assert_eq!(store.lock().unwrap().participants.len(), 3);
    }

    #[tokio::test]
    async fn rejects_an_empty_participant_list() {
        let creator = UserId::generate();
        let (uc, _store) = build(vec![]);

        let err = uc
            .execute(CreateGroupConversationCommand {
                actor_id: creator,
                name: "Trip".to_string(),
                participant_ids: vec![],
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InvalidParticipants)
        ));
    }

    #[tokio::test]
    async fn rejects_one_nonexistent_participant_among_valid_ones_with_no_partial_write() {
        let creator = UserId::generate();
        let valid = UserId::generate();
        let nonexistent = UserId::generate();
        let (uc, store) = build(vec![valid]);

        let err = uc
            .execute(CreateGroupConversationCommand {
                actor_id: creator,
                name: "Trip".to_string(),
                participant_ids: vec![valid, nonexistent],
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::TargetUserNotFound { user_id } if user_id == nonexistent
        ));
        assert_eq!(store.lock().unwrap().conversations.len(), 0);
    }

    #[tokio::test]
    async fn rejects_an_invalid_name() {
        let creator = UserId::generate();
        let b = UserId::generate();
        let (uc, _store) = build(vec![b]);

        let err = uc
            .execute(CreateGroupConversationCommand {
                actor_id: creator,
                name: "   ".to_string(),
                participant_ids: vec![b],
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InvalidConversationName)
        ));
    }
}

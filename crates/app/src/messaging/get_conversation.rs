//! [`GetConversation`]: fetch one conversation and its participants.

use std::sync::Arc;

use kudicall_common::{ConversationId, UserId};
use kudicall_domain::messaging::{Conversation, ConversationParticipant, ConversationRepository};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// A conversation together with its current participants.
#[derive(Debug)]
pub struct GetConversationResult {
    /// The conversation.
    pub conversation: Conversation,
    /// Its participants.
    pub participants: Vec<ConversationParticipant>,
}

/// Fetches one conversation, scoped to a participant caller.
pub struct GetConversation {
    conversations: Arc<dyn ConversationRepository>,
}

impl GetConversation {
    /// Build the use case over the given repository.
    pub fn new(conversations: Arc<dyn ConversationRepository>) -> Self {
        Self { conversations }
    }

    /// # Errors
    /// `DomainError::ConversationNotFound` if `id` doesn't exist, or `actor_id` isn't a participant of it.
    pub async fn execute(
        &self,
        id: ConversationId,
        actor_id: UserId,
    ) -> Result<GetConversationResult, UseCaseError> {
        let conversation = self
            .conversations
            .find_for_participant(id, actor_id)
            .await?
            .ok_or(UseCaseError::Domain(DomainError::ConversationNotFound))?;
        let participants = self.conversations.list_participants(id).await?;
        Ok(GetConversationResult {
            conversation,
            participants,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_domain::messaging::{ConversationKind, ConversationParticipant as Participant};

    use super::*;
    use crate::messaging::testing::{FakeConversationRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn conversation(id: ConversationId, creator: UserId) -> Conversation {
        Conversation {
            id,
            kind: ConversationKind::Direct,
            name: None,
            creator_id: creator,
            store_id: None,
            created_at: t0(),
            updated_at: t0(),
        }
    }

    fn build(seeded: Conversation, participants: Vec<UserId>) -> GetConversation {
        let store: SharedStore = Arc::new(Mutex::new(Store {
            conversations: vec![seeded.clone()],
            participants: participants
                .into_iter()
                .map(|uid| Participant::new(seeded.id, uid, t0()))
                .collect(),
            ..Default::default()
        }));
        let conversations: Arc<dyn ConversationRepository> =
            Arc::new(FakeConversationRepository { store });
        GetConversation::new(conversations)
    }

    #[tokio::test]
    async fn returns_conversation_and_participants_for_a_real_participant() {
        let id = ConversationId::generate();
        let a = UserId::generate();
        let b = UserId::generate();
        let uc = build(conversation(id, a), vec![a, b]);

        let result = uc.execute(id, a).await.unwrap();

        assert_eq!(result.conversation.id, id);
        assert_eq!(result.participants.len(), 2);
    }

    #[tokio::test]
    async fn rejects_a_non_participant() {
        let id = ConversationId::generate();
        let a = UserId::generate();
        let stranger = UserId::generate();
        let uc = build(conversation(id, a), vec![a]);

        let err = uc.execute(id, stranger).await.unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ConversationNotFound)
        ));
    }

    #[tokio::test]
    async fn rejects_a_nonexistent_conversation_with_the_same_error() {
        let id = ConversationId::generate();
        let a = UserId::generate();
        let uc = build(conversation(id, a), vec![a]);

        let err = uc.execute(ConversationId::generate(), a).await.unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ConversationNotFound)
        ));
    }
}

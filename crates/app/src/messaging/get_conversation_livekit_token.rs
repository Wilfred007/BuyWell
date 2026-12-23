//! Mint participant-scoped LiveKit access for a conversation room.

use crate::error::UseCaseError;
use kudicall_common::{ConversationId, UserId};
use kudicall_domain::calls::port::SfuProvider;
use kudicall_domain::messaging::ConversationRepository;
use kudicall_domain::DomainError;
use std::sync::Arc;

/// LiveKit access returned for one conversation room.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationRoomAccess {
    /// Deterministic room name derived from the conversation id.
    pub room_name: String,
    /// Short-lived room-join token.
    pub token: String,
    /// Public websocket URL used by clients.
    pub server_url: String,
}

/// Authorizes a participant and mints their conversation-room token.
pub struct GetConversationLivekitToken {
    conversations: Arc<dyn ConversationRepository>,
    sfu: Arc<dyn SfuProvider>,
}

impl GetConversationLivekitToken {
    /// Creates the room-access use case.
    pub fn new(conversations: Arc<dyn ConversationRepository>, sfu: Arc<dyn SfuProvider>) -> Self {
        Self { conversations, sfu }
    }

    /// Returns room access only when the actor is a conversation participant.
    pub async fn execute(
        &self,
        conversation_id: ConversationId,
        actor_id: UserId,
    ) -> Result<ConversationRoomAccess, UseCaseError> {
        self.conversations
            .find_for_participant(conversation_id, actor_id)
            .await?
            .ok_or(DomainError::ConversationNotFound)?;
        let room_name = format!("chat-{conversation_id}");
        let token = self
            .sfu
            .mint_room_token(&actor_id.to_string(), &room_name)
            .await?;
        Ok(ConversationRoomAccess {
            room_name,
            token,
            server_url: self.sfu.server_url(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::messaging::testing::{
        FakeConversationRepository, FakeSfuProvider, SharedStore, Store,
    };
    use chrono::{TimeZone, Utc};
    use kudicall_domain::messaging::{Conversation, ConversationKind, ConversationParticipant};
    use std::sync::Mutex;

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn fixture(actor_id: UserId) -> (ConversationId, SharedStore) {
        let conversation_id = ConversationId::generate();
        let store = Arc::new(Mutex::new(Store {
            conversations: vec![Conversation {
                id: conversation_id,
                kind: ConversationKind::Direct,
                name: None,
                creator_id: actor_id,
                store_id: None,
                created_at: now(),
                updated_at: now(),
            }],
            participants: vec![ConversationParticipant::new(
                conversation_id,
                actor_id,
                now(),
            )],
            ..Default::default()
        }));
        (conversation_id, store)
    }

    #[tokio::test]
    async fn denies_a_non_participant_without_minting_a_token() {
        let member = UserId::generate();
        let stranger = UserId::generate();
        let (conversation_id, store) = fixture(member);
        let sfu = Arc::new(FakeSfuProvider::default());
        let use_case = GetConversationLivekitToken::new(
            Arc::new(FakeConversationRepository { store }),
            sfu.clone(),
        );

        let error = use_case
            .execute(conversation_id, stranger)
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            UseCaseError::Domain(DomainError::ConversationNotFound)
        ));
        assert!(sfu.token_mints.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn mints_for_the_exact_actor_identity_and_deterministic_room() {
        let actor = UserId::generate();
        let (conversation_id, store) = fixture(actor);
        let sfu = Arc::new(FakeSfuProvider::default());
        let use_case = GetConversationLivekitToken::new(
            Arc::new(FakeConversationRepository { store }),
            sfu.clone(),
        );

        let access = use_case.execute(conversation_id, actor).await.unwrap();

        let expected_room = format!("chat-{conversation_id}");
        assert_eq!(access.room_name, expected_room);
        assert_eq!(access.server_url, "wss://sfu.test");
        assert_eq!(
            sfu.token_mints.lock().unwrap().as_slice(),
            &[(actor.to_string(), expected_room)]
        );
    }
}

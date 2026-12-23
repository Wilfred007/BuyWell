//! [`ListMessages`]: list a conversation's messages, newest-first,
//! cursor-paginated.

use std::sync::Arc;

use kudicall_common::{ConversationId, MessageId, UserId};
use kudicall_domain::messaging::{ConversationRepository, MessageDetail, MessageRepository};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// The largest page size a caller may request, regardless of what the API
/// layer's DTO default is. Enforced here, not at the API layer, so every
/// caller of this use case (HTTP today, anything else later) gets the same
/// guarantee.
const MAX_PAGE_SIZE: u32 = 100;

/// Input for listing a conversation's messages.
#[derive(Debug)]
pub struct ListMessagesCommand {
    /// The conversation to list from.
    pub conversation_id: ConversationId,
    /// The caller — must be a participant of `conversation_id`.
    pub actor_id: UserId,
    /// The last message id of the previous page, or `None` for the first
    /// page.
    pub before: Option<MessageId>,
    /// The requested page size. Clamped to `1..=MAX_PAGE_SIZE`.
    pub limit: u32,
}

/// Lists a conversation's messages, newest-first.
pub struct ListMessages {
    conversations: Arc<dyn ConversationRepository>,
    messages: Arc<dyn MessageRepository>,
}

impl ListMessages {
    /// Build the use case over the given repositories.
    pub fn new(
        conversations: Arc<dyn ConversationRepository>,
        messages: Arc<dyn MessageRepository>,
    ) -> Self {
        Self {
            conversations,
            messages,
        }
    }

    /// # Errors
    /// `DomainError::ConversationNotFound` if the actor isn't a participant of `cmd.conversation_id`.
    pub async fn execute(
        &self,
        cmd: ListMessagesCommand,
    ) -> Result<Vec<MessageDetail>, UseCaseError> {
        let is_participant = self
            .conversations
            .is_participant(cmd.conversation_id, cmd.actor_id)
            .await?;
        if !is_participant {
            return Err(UseCaseError::Domain(DomainError::ConversationNotFound));
        }

        let limit = cmd.limit.clamp(1, MAX_PAGE_SIZE);
        Ok(self
            .messages
            .list_for_conversation(cmd.conversation_id, cmd.before, limit)
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{Duration, TimeZone, Utc};
    use kudicall_domain::messaging::{
        ConversationParticipant as Participant, Message, MessageBody,
    };

    use super::*;
    use crate::messaging::testing::{
        FakeConversationRepository, FakeMessageRepository, SharedStore, Store,
    };

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn seed(conversation_id: ConversationId, participant: UserId, count: usize) -> SharedStore {
        let messages = (0..count)
            .map(|i| {
                Message::new(
                    MessageId::generate(),
                    conversation_id,
                    participant,
                    MessageBody::parse(&format!("message {i}")).unwrap(),
                    t0() + Duration::seconds(i as i64),
                )
            })
            .collect();
        Arc::new(Mutex::new(Store {
            participants: vec![Participant::new(conversation_id, participant, t0())],
            messages,
            ..Default::default()
        }))
    }

    fn build(store: SharedStore) -> ListMessages {
        let conversations: Arc<dyn ConversationRepository> = Arc::new(FakeConversationRepository {
            store: store.clone(),
        });
        let messages: Arc<dyn MessageRepository> = Arc::new(FakeMessageRepository { store });
        ListMessages::new(conversations, messages)
    }

    #[tokio::test]
    async fn returns_messages_newest_first() {
        let conversation_id = ConversationId::generate();
        let user = UserId::generate();
        let store = seed(conversation_id, user, 3);
        let uc = build(store);

        let page = uc
            .execute(ListMessagesCommand {
                conversation_id,
                actor_id: user,
                before: None,
                limit: 10,
            })
            .await
            .unwrap();

        assert_eq!(page.len(), 3);
        assert_eq!(page[0].message.body.as_str(), "message 2");
        assert_eq!(page[1].message.body.as_str(), "message 1");
        assert_eq!(page[2].message.body.as_str(), "message 0");
    }

    #[tokio::test]
    async fn walking_two_pages_covers_every_message_exactly_once_in_order() {
        let conversation_id = ConversationId::generate();
        let user = UserId::generate();
        let store = seed(conversation_id, user, 25);
        let uc = build(store);

        let mut all = Vec::new();
        let mut before = None;
        loop {
            let page = uc
                .execute(ListMessagesCommand {
                    conversation_id,
                    actor_id: user,
                    before,
                    limit: 10,
                })
                .await
                .unwrap();
            if page.is_empty() {
                break;
            }
            before = Some(page.last().unwrap().message.id);
            all.extend(page);
        }

        assert_eq!(all.len(), 25);
        assert_eq!(all[0].message.body.as_str(), "message 24");
        assert_eq!(all[24].message.body.as_str(), "message 0");
        let mut ids: Vec<MessageId> = all.iter().map(|d| d.message.id).collect();
        let unique_count = {
            ids.sort();
            ids.dedup();
            ids.len()
        };
        assert_eq!(unique_count, 25);
    }

    #[tokio::test]
    async fn a_non_participant_is_rejected() {
        let conversation_id = ConversationId::generate();
        let user = UserId::generate();
        let stranger = UserId::generate();
        let store = seed(conversation_id, user, 1);
        let uc = build(store);

        let err = uc
            .execute(ListMessagesCommand {
                conversation_id,
                actor_id: stranger,
                before: None,
                limit: 10,
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ConversationNotFound)
        ));
    }

    #[tokio::test]
    async fn limit_is_clamped_to_the_maximum() {
        let conversation_id = ConversationId::generate();
        let user = UserId::generate();
        let store = seed(conversation_id, user, 150);
        let uc = build(store);

        let page = uc
            .execute(ListMessagesCommand {
                conversation_id,
                actor_id: user,
                before: None,
                limit: 1000,
            })
            .await
            .unwrap();

        assert_eq!(page.len(), MAX_PAGE_SIZE as usize);
    }
}

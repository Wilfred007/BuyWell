//! List group conversations visible to the authenticated participant.

use crate::error::UseCaseError;
use kudicall_common::UserId;
use kudicall_domain::messaging::{Conversation, ConversationRepository};
use std::sync::Arc;

/// Lists only group conversations joined by a user.
pub struct ListGroupConversations {
    conversations: Arc<dyn ConversationRepository>,
}

impl ListGroupConversations {
    /// Creates the group-listing use case.
    pub fn new(conversations: Arc<dyn ConversationRepository>) -> Self {
        Self { conversations }
    }

    /// Returns group conversations the actor currently participates in.
    pub async fn execute(&self, actor_id: UserId) -> Result<Vec<Conversation>, UseCaseError> {
        Ok(self.conversations.list_groups_for_user(actor_id).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::messaging::testing::{FakeConversationRepository, SharedStore, Store};
    use chrono::{TimeZone, Utc};
    use kudicall_common::ConversationId;
    use kudicall_domain::messaging::{ConversationKind, ConversationName, ConversationParticipant};
    use std::sync::Mutex;

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn conversation(
        id: ConversationId,
        creator_id: UserId,
        kind: ConversationKind,
    ) -> Conversation {
        Conversation {
            id,
            kind,
            name: (kind == ConversationKind::Group)
                .then(|| ConversationName::parse("Friends").unwrap()),
            creator_id,
            store_id: None,
            created_at: now(),
            updated_at: now(),
        }
    }

    #[tokio::test]
    async fn returns_only_groups_joined_by_the_actor() {
        let actor = UserId::generate();
        let stranger = UserId::generate();
        let direct_id = ConversationId::generate();
        let group_id = ConversationId::generate();
        let foreign_group_id = ConversationId::generate();
        let store: SharedStore = Arc::new(Mutex::new(Store {
            conversations: vec![
                conversation(direct_id, actor, ConversationKind::Direct),
                conversation(group_id, actor, ConversationKind::Group),
                conversation(foreign_group_id, stranger, ConversationKind::Group),
            ],
            participants: vec![
                ConversationParticipant::new(direct_id, actor, now()),
                ConversationParticipant::new(group_id, actor, now()),
                ConversationParticipant::new(foreign_group_id, stranger, now()),
            ],
            ..Default::default()
        }));
        let use_case = ListGroupConversations::new(Arc::new(FakeConversationRepository { store }));

        let groups = use_case.execute(actor).await.unwrap();

        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].id, group_id);
    }
}

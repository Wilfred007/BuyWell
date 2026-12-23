//! [`ListUserConversations`]: list the conversations the caller
//! participates in.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::messaging::{ConversationRepository, ConversationSummary};

use crate::error::UseCaseError;

/// Lists a user's conversations.
pub struct ListUserConversations {
    conversations: Arc<dyn ConversationRepository>,
}

impl ListUserConversations {
    /// Build the use case over the given repository.
    pub fn new(conversations: Arc<dyn ConversationRepository>) -> Self {
        Self { conversations }
    }

    /// List every conversation `user_id` currently participates in, as chat
    /// list rows: newest activity first, each with the other participant, the
    /// last message, the unread count and the store context, so the client
    /// needs no call per row.
    pub async fn execute(&self, user_id: UserId) -> Result<Vec<ConversationSummary>, UseCaseError> {
        Ok(self.conversations.list_summaries_for_user(user_id).await?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_common::{ConversationId, MessageId};
    use kudicall_domain::messaging::{
        Conversation, ConversationKind, ConversationParticipant as Participant,
        ConversationReadState, Message, MessageBody,
    };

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

    #[tokio::test]
    async fn lists_only_conversations_the_user_participates_in() {
        let mine_id = ConversationId::generate();
        let not_mine_id = ConversationId::generate();
        let user = UserId::generate();
        let stranger_a = UserId::generate();
        let stranger_b = UserId::generate();

        let store: SharedStore = Arc::new(Mutex::new(Store {
            conversations: vec![
                conversation(mine_id, user),
                conversation(not_mine_id, stranger_a),
            ],
            participants: vec![
                Participant::new(mine_id, user, t0()),
                Participant::new(not_mine_id, stranger_a, t0()),
                Participant::new(not_mine_id, stranger_b, t0()),
            ],
            ..Default::default()
        }));
        let conversations: Arc<dyn ConversationRepository> =
            Arc::new(FakeConversationRepository { store });
        let uc = ListUserConversations::new(conversations);

        let result = uc.execute(user).await.unwrap();

        assert_eq!(result.len(), 1);
        assert_eq!(result[0].conversation.id, mine_id);
    }

    #[tokio::test]
    async fn returns_empty_for_a_user_with_no_conversations() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let conversations: Arc<dyn ConversationRepository> =
            Arc::new(FakeConversationRepository { store });
        let uc = ListUserConversations::new(conversations);

        let result = uc.execute(UserId::generate()).await.unwrap();

        assert!(result.is_empty());
    }

    fn sent(conversation: ConversationId, sender: UserId, text: &str, secs: i64) -> Message {
        Message::new(
            MessageId::generate(),
            conversation,
            sender,
            MessageBody::parse(text).unwrap(),
            t0() + chrono::Duration::seconds(secs),
        )
    }

    #[tokio::test]
    async fn rows_carry_the_last_message_the_unread_count_and_the_other_person_newest_first() {
        let me = UserId::generate();
        let ada = UserId::generate();
        let bola = UserId::generate();
        let (older, newer, quiet) = (
            ConversationId::generate(),
            ConversationId::generate(),
            ConversationId::generate(),
        );
        let first = sent(older, ada, "hello", 10);
        let second = sent(older, ada, "are you there", 20);
        let mine = sent(newer, me, "on my way", 40);
        let theirs = sent(newer, bola, "great", 50);
        let mut deleted = sent(newer, bola, "oops", 60);
        deleted.deleted_at = Some(t0());

        let store: SharedStore = Arc::new(Mutex::new(Store {
            conversations: vec![
                conversation(older, ada),
                conversation(newer, bola),
                conversation(quiet, me),
            ],
            participants: vec![
                Participant::new(older, me, t0()),
                Participant::new(older, ada, t0()),
                Participant::new(newer, me, t0()),
                Participant::new(newer, bola, t0()),
                Participant::new(quiet, me, t0()),
            ],
            messages: vec![first.clone(), second.clone(), mine, theirs.clone(), deleted],
            read_states: vec![ConversationReadState {
                conversation_id: older,
                user_id: me,
                last_read_message_id: first.id,
                read_at: t0(),
            }],
            ..Default::default()
        }));
        let uc = ListUserConversations::new(Arc::new(FakeConversationRepository { store }));

        let rows = uc.execute(me).await.unwrap();

        let ids: Vec<_> = rows.iter().map(|r| r.conversation.id).collect();
        assert_eq!(ids, vec![newer, older, quiet], "newest activity first");

        let newer_row = &rows[0];
        assert_eq!(newer_row.other_participant.as_ref().unwrap().id, bola);
        assert_eq!(
            newer_row.last_message.as_ref().unwrap().id,
            theirs.id,
            "a deleted message is not the last"
        );
        assert_eq!(
            newer_row.unread_count, 1,
            "my own and the deleted message do not count"
        );

        let older_row = &rows[1];
        assert_eq!(older_row.last_message.as_ref().unwrap().id, second.id);
        assert_eq!(
            older_row.unread_count, 1,
            "only the message after my read cursor"
        );

        let quiet_row = &rows[2];
        assert!(quiet_row.last_message.is_none());
        assert_eq!(quiet_row.unread_count, 0);
        assert!(quiet_row.other_participant.is_none());
    }
}

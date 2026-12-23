//! Advance a conversation participant's durable read cursor.

use std::sync::Arc;

use kudicall_common::{Clock, ConversationId, MessageId, UserId};
use kudicall_domain::messaging::{
    ConversationReadState, ConversationRepository, MessageEngagementRepository, MessageRepository,
    NewDelivery,
};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Most message ids in one `MessagesRead` event; a larger cursor advance is
/// split so no frame grows unbounded.
pub const MAX_READ_EVENT_IDS: usize = 100;

#[derive(Debug)]
/// Actor-scoped input for advancing a conversation read cursor.
pub struct AdvanceReadCommand {
    /// Authenticated participant.
    pub actor_id: UserId,
    /// Conversation being read.
    pub conversation_id: ConversationId,
    /// Furthest message observed by the client.
    pub through_message_id: MessageId,
}

/// Validates and monotonically advances durable read state.
pub struct AdvanceReadState {
    conversations: Arc<dyn ConversationRepository>,
    messages: Arc<dyn MessageRepository>,
    engagement: Arc<dyn MessageEngagementRepository>,
    clock: Arc<dyn Clock>,
    realtime: Arc<dyn RealtimePublisher>,
}

impl AdvanceReadState {
    /// Builds the use case.
    pub fn new(
        conversations: Arc<dyn ConversationRepository>,
        messages: Arc<dyn MessageRepository>,
        engagement: Arc<dyn MessageEngagementRepository>,
        clock: Arc<dyn Clock>,
        realtime: Arc<dyn RealtimePublisher>,
    ) -> Self {
        Self {
            conversations,
            messages,
            engagement,
            clock,
            realtime,
        }
    }

    /// Advances the cursor and publishes its committed value.
    ///
    /// # Transaction boundary
    ///
    /// The engagement repository moves the cursor and writes the read
    /// receipts for the newly covered incoming messages in one transaction.
    /// Realtime events (`ReadStateAdvanced`, then `MessagesRead` to each
    /// sender) are published after it commits, best-effort.
    ///
    /// # Idempotency
    ///
    /// Retrying with the same or an older message moves nothing, writes no
    /// receipt and publishes no `MessagesRead`.
    ///
    /// # Errors
    ///
    /// [`DomainError::ConversationNotFound`] if the actor is not a participant;
    /// [`DomainError::MessageNotFound`] if the message is not visible in that
    /// conversation.
    pub async fn execute(
        &self,
        command: AdvanceReadCommand,
    ) -> Result<ConversationReadState, UseCaseError> {
        if !self
            .conversations
            .is_participant(command.conversation_id, command.actor_id)
            .await?
        {
            return Err(DomainError::ConversationNotFound.into());
        }
        let message = self
            .messages
            .find_visible(command.through_message_id, command.actor_id)
            .await?
            .ok_or(DomainError::MessageNotFound)?;
        if message.message.conversation_id != command.conversation_id {
            return Err(DomainError::MessageNotFound.into());
        }
        let at = self.clock.now();
        let advance = self
            .engagement
            .advance_read(
                command.conversation_id,
                command.actor_id,
                command.through_message_id,
                at,
            )
            .await?;
        let state = advance.state;
        if let Ok(participants) = self
            .conversations
            .list_participants(command.conversation_id)
            .await
        {
            for participant in participants {
                if let Err(error) = self
                    .realtime
                    .publish(
                        participant.user_id,
                        RealtimeEvent::ReadStateAdvanced {
                            conversation_id: command.conversation_id,
                            user_id: command.actor_id,
                            through_message_id: state.last_read_message_id,
                        },
                    )
                    .await
                {
                    tracing::warn!("failed to publish ReadStateAdvanced: {error}");
                }
            }
        }
        self.publish_messages_read(
            command.conversation_id,
            command.actor_id,
            advance.newly_read,
            at,
        )
        .await;
        Ok(state)
    }

    /// Tells each sender which of their messages were just read, in batches
    /// of at most [`MAX_READ_EVENT_IDS`]. Best-effort and after commit: the
    /// receipts are already durable, and message history carries `read_at`.
    async fn publish_messages_read(
        &self,
        conversation_id: ConversationId,
        read_by: UserId,
        newly_read: Vec<NewDelivery>,
        timestamp: chrono::DateTime<chrono::Utc>,
    ) {
        let mut senders: Vec<UserId> = Vec::new();
        for item in &newly_read {
            if !senders.contains(&item.sender_id) {
                senders.push(item.sender_id);
            }
        }
        for sender in senders {
            let ids: Vec<MessageId> = newly_read
                .iter()
                .filter(|item| item.sender_id == sender)
                .map(|item| item.message_id)
                .collect();
            for chunk in ids.chunks(MAX_READ_EVENT_IDS) {
                if let Err(error) = self
                    .realtime
                    .publish(
                        sender,
                        RealtimeEvent::MessagesRead {
                            conversation_id,
                            message_ids: chunk.to_vec(),
                            read_by,
                            timestamp,
                        },
                    )
                    .await
                {
                    tracing::warn!(%error, %conversation_id, "failed to publish MessagesRead");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{DateTime, Duration, TimeZone, Utc};
    use kudicall_common::TestClock;
    use kudicall_domain::messaging::{Conversation, Message, MessageBody};
    use proptest::prelude::*;

    use super::*;
    use crate::messaging::acknowledge_delivery::{AcknowledgeDelivery, AcknowledgeDeliveryCommand};
    use crate::messaging::testing::{
        FakeConversationRepository, FakeMessageEngagementRepository, FakeMessageRepository,
        FakeRealtimePublisher, FakeReceiptRepository, SharedStore, Store,
    };

    fn t0() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    struct World {
        read: AdvanceReadState,
        ack: AcknowledgeDelivery,
        store: SharedStore,
        realtime: Arc<FakeRealtimePublisher>,
        clock: Arc<TestClock>,
        a: UserId,
        b: UserId,
        conversation: ConversationId,
    }

    fn world() -> World {
        let a = UserId::generate();
        let b = UserId::generate();
        let conversation = ConversationId::generate();
        let (c, participants) = Conversation::create_direct(conversation, a, b, t0()).unwrap();
        let store: SharedStore = Arc::new(Mutex::new(Store {
            conversations: vec![c],
            participants: participants.to_vec(),
            ..Default::default()
        }));
        let realtime = Arc::new(FakeRealtimePublisher::default());
        let clock = Arc::new(TestClock::new(t0()));
        let conversations: Arc<dyn ConversationRepository> = Arc::new(FakeConversationRepository {
            store: store.clone(),
        });
        let read = AdvanceReadState::new(
            conversations.clone(),
            Arc::new(FakeMessageRepository {
                store: store.clone(),
            }),
            Arc::new(FakeMessageEngagementRepository {
                store: store.clone(),
            }),
            clock.clone(),
            realtime.clone(),
        );
        let ack = AcknowledgeDelivery::new(
            conversations,
            Arc::new(FakeReceiptRepository {
                store: store.clone(),
            }),
            clock.clone(),
            realtime.clone(),
        );
        World {
            read,
            ack,
            store,
            realtime,
            clock,
            a,
            b,
            conversation,
        }
    }

    fn send(w: &World, sender: UserId, offset_secs: i64) -> MessageId {
        let message = Message::new(
            MessageId::generate(),
            w.conversation,
            sender,
            MessageBody::parse("hi").unwrap(),
            t0() + Duration::seconds(offset_secs),
        );
        let id = message.id;
        w.store.lock().unwrap().messages.push(message);
        id
    }

    fn read_cmd(w: &World, through: MessageId) -> AdvanceReadCommand {
        AdvanceReadCommand {
            actor_id: w.b,
            conversation_id: w.conversation,
            through_message_id: through,
        }
    }

    type ReadEvent = (UserId, Vec<MessageId>, UserId, DateTime<Utc>);

    fn read_events(w: &World) -> Vec<ReadEvent> {
        w.realtime
            .published
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(user, event)| match event {
                RealtimeEvent::MessagesRead {
                    message_ids,
                    read_by,
                    timestamp,
                    ..
                } => Some((*user, message_ids.clone(), *read_by, *timestamp)),
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn reading_notifies_the_sender_with_the_message_ids_and_read_time() {
        let w = world();
        let m1 = send(&w, w.a, 1);
        let m2 = send(&w, w.a, 2);
        w.clock.advance(Duration::seconds(30));

        w.read.execute(read_cmd(&w, m2)).await.unwrap();

        let events = read_events(&w);
        assert_eq!(events.len(), 1);
        let (to, mut ids, by, at) = events[0].clone();
        ids.sort_by_key(|id| id.as_uuid());
        let mut expected = vec![m1, m2];
        expected.sort_by_key(|id| id.as_uuid());
        assert_eq!(to, w.a);
        assert_eq!(ids, expected);
        assert_eq!(by, w.b);
        assert_eq!(at, t0() + Duration::seconds(30));
    }

    #[tokio::test]
    async fn a_large_cursor_advance_is_split_into_bounded_batches() {
        let w = world();
        let mut last = None;
        for i in 0..250 {
            last = Some(send(&w, w.a, i));
        }

        w.read.execute(read_cmd(&w, last.unwrap())).await.unwrap();

        let mut sizes: Vec<usize> = read_events(&w).iter().map(|e| e.1.len()).collect();
        sizes.sort_unstable();
        assert_eq!(sizes, vec![50, 100, 100]);
    }

    #[tokio::test]
    async fn re_reading_the_same_message_publishes_no_second_messages_read() {
        let w = world();
        let m1 = send(&w, w.a, 1);
        w.read.execute(read_cmd(&w, m1)).await.unwrap();

        w.read.execute(read_cmd(&w, m1)).await.unwrap();

        assert_eq!(read_events(&w).len(), 1);
    }

    #[tokio::test]
    async fn a_read_after_a_delivery_ack_keeps_the_first_delivery_time() {
        let w = world();
        let m1 = send(&w, w.a, 1);
        w.clock.advance(Duration::seconds(5));
        w.ack
            .execute(AcknowledgeDeliveryCommand {
                actor_id: w.b,
                conversation_id: w.conversation,
                message_ids: vec![m1],
            })
            .await
            .unwrap();
        w.clock.advance(Duration::seconds(10));

        w.read.execute(read_cmd(&w, m1)).await.unwrap();

        let store = w.store.lock().unwrap();
        let receipt = store.receipts[0].2;
        assert_eq!(receipt.delivered_at, t0() + Duration::seconds(5));
        assert_eq!(receipt.read_at, Some(t0() + Duration::seconds(15)));
    }

    #[tokio::test]
    async fn a_non_participant_cannot_advance_a_cursor() {
        let w = world();
        let m1 = send(&w, w.a, 1);
        let err = w
            .read
            .execute(AdvanceReadCommand {
                actor_id: UserId::generate(),
                conversation_id: w.conversation,
                through_message_id: m1,
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ConversationNotFound)
        ));
    }

    #[derive(Debug, Clone)]
    enum Step {
        Ack(Vec<usize>),
        Read(usize),
    }

    fn step() -> impl Strategy<Value = Step> {
        prop_oneof![
            proptest::collection::vec(0usize..5, 1..4).prop_map(Step::Ack),
            (0usize..5).prop_map(Step::Read),
        ]
    }

    proptest! {
        /// Whatever order acknowledgements and reads arrive in, a receipt's
        /// `read_at` is never before its `delivered_at`, and neither
        /// timestamp ever changes or disappears once set.
        #[test]
        fn receipts_never_regress_under_any_ack_and_read_interleaving(
            steps in proptest::collection::vec(step(), 1..12),
        ) {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .build()
                .expect("a current-thread runtime");
            runtime.block_on(async move {
                let w = world();
                let messages: Vec<MessageId> =
                    (0..5).map(|i| send(&w, w.a, i)).collect();
                let mut seen: std::collections::HashMap<
                    MessageId,
                    (DateTime<Utc>, Option<DateTime<Utc>>),
                > = std::collections::HashMap::new();

                for step in steps {
                    w.clock.advance(Duration::seconds(7));
                    match step {
                        Step::Ack(indexes) => {
                            let ids = indexes.iter().map(|i| messages[*i]).collect();
                            w.ack
                                .execute(AcknowledgeDeliveryCommand {
                                    actor_id: w.b,
                                    conversation_id: w.conversation,
                                    message_ids: ids,
                                })
                                .await
                                .expect("acks of the recipient's messages are accepted");
                        }
                        Step::Read(i) => {
                            w.read
                                .execute(read_cmd(&w, messages[i]))
                                .await
                                .expect("reads of visible messages succeed");
                        }
                    }
                    let store = w.store.lock().unwrap();
                    for (id, _, receipt) in &store.receipts {
                        if let Some(read_at) = receipt.read_at {
                            prop_assert!(read_at >= receipt.delivered_at);
                        }
                        if let Some((delivered, read)) = seen.get(id) {
                            prop_assert_eq!(*delivered, receipt.delivered_at);
                            if read.is_some() {
                                prop_assert_eq!(*read, receipt.read_at);
                            }
                        }
                        seen.insert(*id, (receipt.delivered_at, receipt.read_at));
                    }
                }
                Ok(())
            })?;
        }
    }
}

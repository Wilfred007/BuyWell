//! Record that a recipient device stored a batch of messages.

use std::sync::Arc;

use kudicall_common::{Clock, ConversationId, MessageId, UserId};
use kudicall_domain::messaging::{ConversationKind, ConversationRepository, ReceiptRepository};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Most message ids one acknowledgement may carry. Published in the realtime
/// API docs; larger batches are refused rather than truncated.
pub const MAX_ACK_BATCH: usize = 100;

/// Input for a delivery acknowledgement. `actor_id` comes from the verified
/// socket session, never from the frame.
#[derive(Debug)]
pub struct AcknowledgeDeliveryCommand {
    /// The authenticated account acknowledging receipt.
    pub actor_id: UserId,
    /// Conversation the messages belong to.
    pub conversation_id: ConversationId,
    /// Messages the actor's device persisted. Duplicates are ignored.
    pub message_ids: Vec<MessageId>,
}

/// What the acknowledging client may treat as committed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeliveryReceipt {
    /// Conversation the ids belong to.
    pub conversation_id: ConversationId,
    /// Every distinct id in the request, including ones acknowledged before.
    pub accepted: Vec<MessageId>,
}

/// Validates and persists delivery receipts, then tells each sender.
pub struct AcknowledgeDelivery {
    conversations: Arc<dyn ConversationRepository>,
    receipts: Arc<dyn ReceiptRepository>,
    clock: Arc<dyn Clock>,
    realtime: Arc<dyn RealtimePublisher>,
}

impl AcknowledgeDelivery {
    /// Builds the use case.
    pub fn new(
        conversations: Arc<dyn ConversationRepository>,
        receipts: Arc<dyn ReceiptRepository>,
        clock: Arc<dyn Clock>,
        realtime: Arc<dyn RealtimePublisher>,
    ) -> Self {
        Self {
            conversations,
            receipts,
            clock,
            realtime,
        }
    }

    /// Records delivery of `command.message_ids` to `command.actor_id`.
    ///
    /// # Transaction boundary
    ///
    /// The receipt repository validates every id and inserts the receipts in
    /// one database transaction. Realtime notification happens after it
    /// commits and is best-effort: a lost event is recovered from the
    /// `delivered_at` field in message history. Nothing external is called
    /// inside the transaction.
    ///
    /// # Idempotency
    ///
    /// Receipts are keyed by `(message, recipient)`. A repeated or concurrent
    /// acknowledgement, from any device and under any transport id, keeps the
    /// first timestamp and notifies nobody a second time.
    ///
    /// # Errors
    ///
    /// - [`UseCaseError::InvalidReceiptBatch`] if the batch is empty or has
    ///   more than [`MAX_ACK_BATCH`] distinct ids.
    /// - [`DomainError::ReceiptRejected`] if the actor is not a participant,
    ///   a message is outside the conversation, or the actor sent it. One
    ///   error for all three so ids cannot be probed.
    pub async fn execute(
        &self,
        command: AcknowledgeDeliveryCommand,
    ) -> Result<DeliveryReceipt, UseCaseError> {
        let mut message_ids: Vec<MessageId> = Vec::with_capacity(command.message_ids.len());
        for id in command.message_ids {
            if !message_ids.contains(&id) {
                message_ids.push(id);
            }
        }
        if message_ids.is_empty() || message_ids.len() > MAX_ACK_BATCH {
            return Err(UseCaseError::InvalidReceiptBatch);
        }

        let conversation = self
            .conversations
            .find_for_participant(command.conversation_id, command.actor_id)
            .await?
            .ok_or(DomainError::ReceiptRejected)?;
        if conversation.kind != ConversationKind::Direct {
            // Group receipts are out of scope: accept so the client stops
            // retrying, but record nothing.
            return Ok(DeliveryReceipt {
                conversation_id: command.conversation_id,
                accepted: message_ids,
            });
        }

        let outcome = self
            .receipts
            .acknowledge_delivery(
                command.conversation_id,
                command.actor_id,
                &message_ids,
                self.clock.now(),
            )
            .await?;

        let mut senders: Vec<UserId> = Vec::new();
        for delivery in &outcome.newly_delivered {
            if !senders.contains(&delivery.sender_id) {
                senders.push(delivery.sender_id);
            }
        }
        for sender in senders {
            let ids: Vec<MessageId> = outcome
                .newly_delivered
                .iter()
                .filter(|d| d.sender_id == sender)
                .map(|d| d.message_id)
                .collect();
            if let Err(error) = self
                .realtime
                .publish(
                    sender,
                    RealtimeEvent::MessagesDelivered {
                        conversation_id: command.conversation_id,
                        message_ids: ids,
                        timestamp: outcome.delivered_at,
                    },
                )
                .await
            {
                tracing::warn!(%error, conversation_id = %command.conversation_id,
                    "failed to publish MessagesDelivered");
            }
        }

        Ok(DeliveryReceipt {
            conversation_id: command.conversation_id,
            accepted: outcome.accepted,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;
    use chrono::{DateTime, TimeZone, Utc};
    use kudicall_common::TestClock;
    use kudicall_domain::messaging::{Conversation, ConversationName, Message, MessageBody};

    use super::*;
    use crate::messaging::testing::{
        FakeConversationRepository, FakeRealtimePublisher, FakeReceiptRepository, SharedStore,
        Store,
    };

    fn t0() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    struct World {
        uc: AcknowledgeDelivery,
        store: SharedStore,
        realtime: Arc<FakeRealtimePublisher>,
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
        let uc = AcknowledgeDelivery::new(
            Arc::new(FakeConversationRepository {
                store: store.clone(),
            }),
            Arc::new(FakeReceiptRepository {
                store: store.clone(),
            }),
            Arc::new(TestClock::new(t0())),
            realtime.clone(),
        );
        World {
            uc,
            store,
            realtime,
            a,
            b,
            conversation,
        }
    }

    fn send(w: &World, conversation: ConversationId, sender: UserId) -> MessageId {
        let message = Message::new(
            MessageId::generate(),
            conversation,
            sender,
            MessageBody::parse("hi").unwrap(),
            t0(),
        );
        let id = message.id;
        w.store.lock().unwrap().messages.push(message);
        id
    }

    fn command(w: &World, actor: UserId, ids: Vec<MessageId>) -> AcknowledgeDeliveryCommand {
        AcknowledgeDeliveryCommand {
            actor_id: actor,
            conversation_id: w.conversation,
            message_ids: ids,
        }
    }

    fn delivered_events(w: &World) -> Vec<(UserId, Vec<MessageId>)> {
        w.realtime
            .published
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(user, event)| match event {
                RealtimeEvent::MessagesDelivered { message_ids, .. } => {
                    Some((*user, message_ids.clone()))
                }
                _ => None,
            })
            .collect()
    }

    #[tokio::test]
    async fn an_ack_persists_receipts_and_notifies_the_sender_once() {
        let w = world();
        let m1 = send(&w, w.conversation, w.a);
        let m2 = send(&w, w.conversation, w.a);

        let receipt = w.uc.execute(command(&w, w.b, vec![m1, m2])).await.unwrap();

        assert_eq!(receipt.accepted, vec![m1, m2]);
        assert_eq!(w.store.lock().unwrap().receipts.len(), 2);
        assert_eq!(delivered_events(&w), vec![(w.a, vec![m1, m2])]);
        let published = w.realtime.published.lock().unwrap();
        match &published[0].1 {
            RealtimeEvent::MessagesDelivered { timestamp, .. } => assert_eq!(*timestamp, t0()),
            other => panic!("unexpected event {other:?}"),
        }
    }

    #[tokio::test]
    async fn a_repeated_ack_is_accepted_but_notifies_nobody_again() {
        let w = world();
        let m1 = send(&w, w.conversation, w.a);
        w.uc.execute(command(&w, w.b, vec![m1])).await.unwrap();

        let again = w.uc.execute(command(&w, w.b, vec![m1])).await.unwrap();

        assert_eq!(again.accepted, vec![m1]);
        assert_eq!(delivered_events(&w).len(), 1);
        assert_eq!(w.store.lock().unwrap().receipts.len(), 1);
    }

    #[tokio::test]
    async fn duplicate_ids_in_one_request_are_collapsed() {
        let w = world();
        let m1 = send(&w, w.conversation, w.a);

        let receipt =
            w.uc.execute(command(&w, w.b, vec![m1, m1, m1]))
                .await
                .unwrap();

        assert_eq!(receipt.accepted, vec![m1]);
        assert_eq!(delivered_events(&w), vec![(w.a, vec![m1])]);
    }

    #[tokio::test]
    async fn an_empty_batch_is_invalid() {
        let w = world();
        let err = w.uc.execute(command(&w, w.b, vec![])).await.unwrap_err();
        assert!(matches!(err, UseCaseError::InvalidReceiptBatch));
    }

    #[tokio::test]
    async fn more_than_the_batch_limit_is_invalid_and_exactly_the_limit_is_fine() {
        let w = world();
        let ids: Vec<MessageId> = (0..=MAX_ACK_BATCH)
            .map(|_| send(&w, w.conversation, w.a))
            .collect();

        let err =
            w.uc.execute(command(&w, w.b, ids.clone()))
                .await
                .unwrap_err();
        assert!(matches!(err, UseCaseError::InvalidReceiptBatch));
        assert!(w.store.lock().unwrap().receipts.is_empty());

        let ok =
            w.uc.execute(command(&w, w.b, ids[..MAX_ACK_BATCH].to_vec()))
                .await
                .unwrap();
        assert_eq!(ok.accepted.len(), MAX_ACK_BATCH);
    }

    #[tokio::test]
    async fn acknowledging_your_own_message_is_rejected_with_nothing_written() {
        let w = world();
        let mine = send(&w, w.conversation, w.a);

        let err =
            w.uc.execute(command(&w, w.a, vec![mine]))
                .await
                .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ReceiptRejected)
        ));
        assert!(w.store.lock().unwrap().receipts.is_empty());
        assert!(delivered_events(&w).is_empty());
    }

    #[tokio::test]
    async fn a_message_from_another_conversation_rejects_the_whole_batch() {
        let w = world();
        let here = send(&w, w.conversation, w.a);
        let elsewhere = send(&w, ConversationId::generate(), w.a);

        let err =
            w.uc.execute(command(&w, w.b, vec![here, elsewhere]))
                .await
                .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ReceiptRejected)
        ));
        assert!(w.store.lock().unwrap().receipts.is_empty());
    }

    #[tokio::test]
    async fn a_non_participant_cannot_acknowledge() {
        let w = world();
        let m1 = send(&w, w.conversation, w.a);
        let stranger = UserId::generate();

        let err =
            w.uc.execute(command(&w, stranger, vec![m1]))
                .await
                .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ReceiptRejected)
        ));
        assert!(w.store.lock().unwrap().receipts.is_empty());
    }

    #[tokio::test]
    async fn a_group_ack_is_accepted_without_recording_anything() {
        let w = world();
        let c = UserId::generate();
        let group_id = ConversationId::generate();
        let (group, members) = Conversation::create_group(
            group_id,
            w.a,
            ConversationName::parse("trip").unwrap(),
            vec![w.a, w.b, c],
            t0(),
        )
        .unwrap();
        {
            let mut store = w.store.lock().unwrap();
            store.conversations.push(group);
            store.participants.extend(members);
        }
        let m1 = send(&w, group_id, w.a);

        let receipt =
            w.uc.execute(AcknowledgeDeliveryCommand {
                actor_id: w.b,
                conversation_id: group_id,
                message_ids: vec![m1],
            })
            .await
            .unwrap();

        assert_eq!(receipt.accepted, vec![m1]);
        assert!(w.store.lock().unwrap().receipts.is_empty());
        assert!(delivered_events(&w).is_empty());
    }

    struct FailingPublisher;

    #[async_trait]
    impl RealtimePublisher for FailingPublisher {
        async fn publish(&self, _: UserId, _: RealtimeEvent) -> Result<(), DomainError> {
            Err(DomainError::Storage("redis down".to_string()))
        }
    }

    #[tokio::test]
    async fn a_failed_notification_does_not_fail_the_ack() {
        let w = world();
        let m1 = send(&w, w.conversation, w.a);
        let uc = AcknowledgeDelivery::new(
            Arc::new(FakeConversationRepository {
                store: w.store.clone(),
            }),
            Arc::new(FakeReceiptRepository {
                store: w.store.clone(),
            }),
            Arc::new(TestClock::new(t0())),
            Arc::new(FailingPublisher),
        );

        let receipt = uc.execute(command(&w, w.b, vec![m1])).await.unwrap();

        assert_eq!(receipt.accepted, vec![m1]);
        assert_eq!(w.store.lock().unwrap().receipts.len(), 1);
    }
}

//! [`SendMessage`]: send a plain-text message into a conversation the
//! caller participates in.

use std::sync::Arc;

use kudicall_common::{Clock, ConversationId, MessageId, UserId};
use kudicall_domain::messaging::{
    ConversationRepository, Message, MessageBody, MessageDetail, MessageRepository,
};
use kudicall_domain::promotion::ActivityActionType;
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;
use crate::promotion::RecordActivityEvent;

/// Input for sending a message.
#[derive(Debug)]
pub struct SendMessageCommand {
    /// The conversation to send into.
    pub conversation_id: ConversationId,
    /// The sender — always the authenticated actor's own id.
    pub sender_id: UserId,
    /// The message text.
    pub body: String,
}

/// Sends a message into a conversation.
pub struct SendMessage {
    conversations: Arc<dyn ConversationRepository>,
    messages: Arc<dyn MessageRepository>,
    clock: Arc<dyn Clock>,
    realtime: Arc<dyn RealtimePublisher>,
    activity: Option<Arc<RecordActivityEvent>>,
}

impl SendMessage {
    /// Build the use case over the given repositories and clock.
    pub fn new(
        conversations: Arc<dyn ConversationRepository>,
        messages: Arc<dyn MessageRepository>,
        clock: Arc<dyn Clock>,
        realtime: Arc<dyn RealtimePublisher>,
    ) -> Self {
        Self {
            conversations,
            messages,
            clock,
            realtime,
            activity: None,
        }
    }

    /// Also record a promotion-leaderboard activity event for the sender
    /// on every successful send. Additive and optional so existing
    /// callers/tests are unaffected until a composition root opts in.
    pub fn with_activity_tracking(mut self, activity: Arc<RecordActivityEvent>) -> Self {
        self.activity = Some(activity);
        self
    }

    /// # Errors
    /// - `DomainError::ConversationNotFound` if the sender isn't a participant of `cmd.conversation_id`.
    /// - `DomainError::InvalidMessageBody` if `cmd.body` is empty or over length.
    pub async fn execute(&self, cmd: SendMessageCommand) -> Result<MessageDetail, UseCaseError> {
        let is_participant = self
            .conversations
            .is_participant(cmd.conversation_id, cmd.sender_id)
            .await?;
        if !is_participant {
            return Err(UseCaseError::Domain(DomainError::ConversationNotFound));
        }

        let body = MessageBody::parse(&cmd.body)?;
        let message = Message::new(
            MessageId::generate(),
            cmd.conversation_id,
            cmd.sender_id,
            body,
            self.clock.now(),
        );
        self.messages.append(&message).await?;

        if let Some(activity) = &self.activity {
            activity
                .record(cmd.sender_id, ActivityActionType::MessageSent)
                .await;
        }

        // Best-effort, fanned out to every participant including the sender
        // (their other devices need it too). A lookup failure or a publish
        // failure must not fail an already-sent message — same reasoning as
        // VerifyOtp's PhoneHashRegistrar call,
        // crates/app/src/identity/verify_otp.rs:164-171.
        match self
            .conversations
            .list_participants(cmd.conversation_id)
            .await
        {
            Ok(participants) => {
                for participant in participants {
                    if let Err(e) = self
                        .realtime
                        .publish(
                            participant.user_id,
                            RealtimeEvent::MessageSent {
                                conversation_id: cmd.conversation_id,
                                message_id: message.id,
                                sender_id: cmd.sender_id,
                            },
                        )
                        .await
                    {
                        tracing::warn!("failed to publish MessageSent event: {e}");
                    }
                }
            }
            Err(e) => {
                tracing::warn!("failed to list participants for MessageSent fanout: {e}");
            }
        }

        Ok(MessageDetail {
            message,
            attachment: None,
            media: None,
            payment_request: None,
            money_sent: None,
            product_card: None,
            receipt: None,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_common::TestClock;
    use kudicall_domain::messaging::ConversationParticipant as Participant;

    use super::*;
    use crate::messaging::testing::{
        FakeConversationRepository, FakeMessageRepository, SharedStore, Store,
    };

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn build(
        conversation_id: ConversationId,
        participants: Vec<UserId>,
    ) -> (SendMessage, SharedStore) {
        let store: SharedStore = Arc::new(Mutex::new(Store {
            participants: participants
                .into_iter()
                .map(|uid| Participant::new(conversation_id, uid, t0()))
                .collect(),
            ..Default::default()
        }));
        let conversations: Arc<dyn ConversationRepository> = Arc::new(FakeConversationRepository {
            store: store.clone(),
        });
        let messages: Arc<dyn MessageRepository> = Arc::new(FakeMessageRepository {
            store: store.clone(),
        });
        let uc = SendMessage::new(
            conversations,
            messages,
            Arc::new(TestClock::new(t0())),
            Arc::new(crate::messaging::testing::FakeRealtimePublisher::default()),
        );
        (uc, store)
    }

    #[tokio::test]
    async fn a_participant_can_send_a_message() {
        let conversation_id = ConversationId::generate();
        let sender = UserId::generate();
        let (uc, store) = build(conversation_id, vec![sender]);

        let message = uc
            .execute(SendMessageCommand {
                conversation_id,
                sender_id: sender,
                body: "hello".to_string(),
            })
            .await
            .unwrap();

        assert_eq!(message.message.body.as_str(), "hello");
        assert_eq!(message.message.created_at, t0());
        assert_eq!(message.attachment, None);
        assert_eq!(store.lock().unwrap().messages.len(), 1);
    }

    #[tokio::test]
    async fn a_non_participant_is_rejected() {
        let conversation_id = ConversationId::generate();
        let sender = UserId::generate();
        let (uc, _store) = build(conversation_id, vec![]);

        let err = uc
            .execute(SendMessageCommand {
                conversation_id,
                sender_id: sender,
                body: "hello".to_string(),
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ConversationNotFound)
        ));
    }

    #[tokio::test]
    async fn an_empty_body_is_rejected() {
        let conversation_id = ConversationId::generate();
        let sender = UserId::generate();
        let (uc, _store) = build(conversation_id, vec![sender]);

        let err = uc
            .execute(SendMessageCommand {
                conversation_id,
                sender_id: sender,
                body: "   ".to_string(),
            })
            .await
            .unwrap_err();

        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InvalidMessageBody)
        ));
    }

    #[tokio::test]
    async fn publishes_message_sent_to_every_participant_including_the_sender() {
        let conversation_id = ConversationId::generate();
        let sender = UserId::generate();
        let other = UserId::generate();
        let store: SharedStore = Arc::new(Mutex::new(Store {
            participants: vec![
                Participant::new(conversation_id, sender, t0()),
                Participant::new(conversation_id, other, t0()),
            ],
            ..Default::default()
        }));
        let conversations: Arc<dyn ConversationRepository> = Arc::new(FakeConversationRepository {
            store: store.clone(),
        });
        let messages: Arc<dyn MessageRepository> = Arc::new(FakeMessageRepository {
            store: store.clone(),
        });
        let realtime = Arc::new(crate::messaging::testing::FakeRealtimePublisher::default());

        let message = SendMessage::new(
            conversations,
            messages,
            Arc::new(TestClock::new(t0())),
            realtime.clone(),
        )
        .execute(SendMessageCommand {
            conversation_id,
            sender_id: sender,
            body: "hello".to_string(),
        })
        .await
        .unwrap();

        let published = realtime.published.lock().unwrap();
        assert_eq!(
            published.len(),
            2,
            "both participants, including the sender"
        );
        for (user_id, event) in published.iter() {
            assert_eq!(
                *event,
                kudicall_domain::realtime::RealtimeEvent::MessageSent {
                    conversation_id,
                    message_id: message.message.id,
                    sender_id: sender,
                }
            );
            assert!(*user_id == sender || *user_id == other);
        }
    }
}

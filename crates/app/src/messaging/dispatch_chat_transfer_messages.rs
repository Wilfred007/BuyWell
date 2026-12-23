//! Deliver ledger-backed chat transfers from the transactional outbox.

use std::sync::Arc;

use kudicall_common::{Clock, ConversationId, LedgerTransactionId, Money, UserId};
use kudicall_domain::messaging::{ChatTransferDeliveryRepository, ChatTransferPayload};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::wallet::port::{Outbox, OutboxMessageKind};
use kudicall_domain::DomainError;
use serde::{Deserialize, Serialize};

use crate::error::UseCaseError;
use crate::wallet::outbox_backoff::{BackoffDecision, OutboxBackoff};

#[derive(Debug, Serialize, Deserialize)]
struct ChatTransferWire {
    conversation_id: ConversationId,
    sender_id: UserId,
    recipient_id: UserId,
    transaction_id: LedgerTransactionId,
    amount: Money,
    note: Option<String>,
}

impl From<&ChatTransferPayload> for ChatTransferWire {
    fn from(payload: &ChatTransferPayload) -> Self {
        Self {
            conversation_id: payload.conversation_id,
            sender_id: payload.sender_id,
            recipient_id: payload.recipient_id,
            transaction_id: payload.transaction_id,
            amount: payload.amount,
            note: payload.note.clone(),
        }
    }
}

impl From<ChatTransferWire> for ChatTransferPayload {
    fn from(payload: ChatTransferWire) -> Self {
        Self {
            conversation_id: payload.conversation_id,
            sender_id: payload.sender_id,
            recipient_id: payload.recipient_id,
            transaction_id: payload.transaction_id,
            amount: payload.amount,
            note: payload.note,
        }
    }
}

/// Encodes a durable payload outside the domain layer.
pub(crate) fn encode_payload(payload: &ChatTransferPayload) -> Result<String, DomainError> {
    serde_json::to_string(&ChatTransferWire::from(payload)).map_err(|error| {
        DomainError::Storage(format!("could not encode chat transfer payload: {error}"))
    })
}

fn decode_payload(raw: &str) -> Result<ChatTransferPayload, DomainError> {
    serde_json::from_str::<ChatTransferWire>(raw)
        .map(Into::into)
        .map_err(|error| {
            DomainError::Storage(format!("could not decode chat transfer payload: {error}"))
        })
}

/// Result of one chat-transfer delivery pass.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct ChatTransferDispatchReport {
    /// Due rows claimed.
    pub claimed: usize,
    /// Timeline messages committed.
    pub delivered: usize,
    /// Transient failures rescheduled.
    pub retried: usize,
    /// Permanently malformed or exhausted rows abandoned.
    pub dead: usize,
}

/// Drains chat-transfer instructions without ever claiming payout rows.
pub struct DispatchChatTransferMessages {
    outbox: Arc<dyn Outbox>,
    deliveries: Arc<dyn ChatTransferDeliveryRepository>,
    backoff: OutboxBackoff,
    clock: Arc<dyn Clock>,
    realtime: Arc<dyn RealtimePublisher>,
}

impl DispatchChatTransferMessages {
    /// Builds the worker.
    pub fn new(
        outbox: Arc<dyn Outbox>,
        deliveries: Arc<dyn ChatTransferDeliveryRepository>,
        backoff: OutboxBackoff,
        clock: Arc<dyn Clock>,
        realtime: Arc<dyn RealtimePublisher>,
    ) -> Self {
        Self {
            outbox,
            deliveries,
            backoff,
            clock,
            realtime,
        }
    }

    /// Runs one bounded pass. Per-row failures do not stop the batch.
    pub async fn run_once(&self, limit: u32) -> Result<ChatTransferDispatchReport, UseCaseError> {
        let now = self.clock.now();
        let claimed = self
            .outbox
            .claim_kind(OutboxMessageKind::ChatTransferMessage, limit, now)
            .await?;
        let mut report = ChatTransferDispatchReport {
            claimed: claimed.len(),
            ..ChatTransferDispatchReport::default()
        };

        for row in claimed {
            let payload = match decode_payload(row.payload()) {
                Ok(payload) => payload,
                Err(error) => {
                    self.outbox.mark_dead(row.id(), now).await?;
                    report.dead += 1;
                    tracing::error!(outbox_message_id = %row.id(), %error, "malformed chat transfer was abandoned");
                    continue;
                }
            };

            match self.deliveries.deliver(row.id(), &payload, now).await {
                Ok(message) => {
                    report.delivered += 1;
                    for user_id in [payload.sender_id, payload.recipient_id] {
                        if let Err(error) = self
                            .realtime
                            .publish(
                                user_id,
                                RealtimeEvent::MessageSent {
                                    conversation_id: message.conversation_id,
                                    message_id: message.id,
                                    sender_id: message.sender_id,
                                },
                            )
                            .await
                        {
                            tracing::warn!(%error, "failed to publish chat transfer MessageSent");
                        }
                    }
                }
                Err(error) => {
                    let attempts = row.attempts() + 1;
                    match self.backoff.decide(attempts, now) {
                        BackoffDecision::RetryAt(at) => {
                            self.outbox.mark_failed(row.id(), at).await?;
                            report.retried += 1;
                        }
                        BackoffDecision::Dead => {
                            self.outbox.mark_dead(row.id(), now).await?;
                            report.dead += 1;
                            tracing::error!(outbox_message_id = %row.id(), %error, "chat transfer delivery exhausted its attempts");
                        }
                    }
                }
            }
        }
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use chrono::{DateTime, Utc};
    use kudicall_common::{Currency, MessageId, OutboxMessageId, TestClock};
    use kudicall_domain::messaging::{Message, MessageBody, MessageKind};
    use rust_decimal::dec;
    use std::collections::HashMap;
    use std::num::NonZeroU32;
    use std::sync::Mutex;

    use crate::wallet::testing::{FakeRealtimePublisher, FakeWorkerOutbox};

    fn now() -> DateTime<Utc> {
        DateTime::from_timestamp(1_786_000_000, 0).unwrap()
    }

    fn payload() -> ChatTransferPayload {
        ChatTransferPayload {
            conversation_id: ConversationId::generate(),
            sender_id: UserId::generate(),
            recipient_id: UserId::generate(),
            transaction_id: LedgerTransactionId::generate(),
            amount: Money::new(dec!(1250.50), Currency::Ngn).unwrap(),
            note: Some("Lunch".to_string()),
        }
    }

    fn backoff() -> OutboxBackoff {
        OutboxBackoff::new(
            NonZeroU32::new(2).unwrap(),
            NonZeroU32::new(60).unwrap(),
            NonZeroU32::new(3).unwrap(),
        )
    }

    struct FakeDeliveries {
        outbox: FakeWorkerOutbox,
        messages: Mutex<HashMap<LedgerTransactionId, Message>>,
        realtime: Arc<FakeRealtimePublisher>,
    }

    #[async_trait]
    impl ChatTransferDeliveryRepository for FakeDeliveries {
        async fn deliver(
            &self,
            outbox_id: OutboxMessageId,
            payload: &ChatTransferPayload,
            at: DateTime<Utc>,
        ) -> Result<Message, DomainError> {
            assert!(
                self.realtime.published.lock().unwrap().is_empty(),
                "realtime must not be emitted before persistence returns"
            );
            let message = self
                .messages
                .lock()
                .unwrap()
                .entry(payload.transaction_id)
                .or_insert_with(|| {
                    let mut message = Message::new(
                        MessageId::generate(),
                        payload.conversation_id,
                        payload.sender_id,
                        MessageBody::parse(&payload.transaction_id.to_string()).unwrap(),
                        at,
                    );
                    message.kind = MessageKind::MoneySent;
                    message
                })
                .clone();
            self.outbox.mark_dispatched(outbox_id, at).await?;
            Ok(message)
        }
    }

    #[tokio::test]
    async fn malformed_payload_is_dead_without_realtime() {
        let outbox = FakeWorkerOutbox::new();
        let id = OutboxMessageId::generate();
        outbox.seed(
            id,
            OutboxMessageKind::ChatTransferMessage,
            "not json",
            now(),
        );
        let realtime = Arc::new(FakeRealtimePublisher::default());
        let deliveries = Arc::new(FakeDeliveries {
            outbox: outbox.clone(),
            messages: Mutex::new(HashMap::new()),
            realtime: realtime.clone(),
        });
        let worker = DispatchChatTransferMessages::new(
            Arc::new(outbox.clone()),
            deliveries,
            backoff(),
            Arc::new(TestClock::new(now())),
            realtime.clone(),
        );

        let report = worker.run_once(10).await.unwrap();

        assert_eq!(report.dead, 1);
        assert!(outbox.is_dead(id));
        assert!(realtime.published.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn successful_delivery_is_idempotent_and_then_publishes_to_both_users() {
        let outbox = FakeWorkerOutbox::new();
        let id = OutboxMessageId::generate();
        let payload = payload();
        outbox.seed(
            id,
            OutboxMessageKind::ChatTransferMessage,
            encode_payload(&payload).unwrap(),
            now(),
        );
        let realtime = Arc::new(FakeRealtimePublisher::default());
        let deliveries = Arc::new(FakeDeliveries {
            outbox: outbox.clone(),
            messages: Mutex::new(HashMap::new()),
            realtime: realtime.clone(),
        });
        let worker = DispatchChatTransferMessages::new(
            Arc::new(outbox.clone()),
            deliveries.clone(),
            backoff(),
            Arc::new(TestClock::new(now())),
            realtime.clone(),
        );

        let report = worker.run_once(10).await.unwrap();

        assert_eq!(report.delivered, 1);
        assert!(outbox.is_dispatched(id));
        assert_eq!(deliveries.messages.lock().unwrap().len(), 1);
        {
            let published = realtime.published.lock().unwrap();
            assert_eq!(published.len(), 2);
            assert!(published.iter().any(|(user, _)| *user == payload.sender_id));
            assert!(published
                .iter()
                .any(|(user, _)| *user == payload.recipient_id));
        }
        let replay = worker.run_once(10).await.unwrap();
        assert_eq!(replay.claimed, 0);
        assert_eq!(deliveries.messages.lock().unwrap().len(), 1);
    }
}

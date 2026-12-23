//! Create a pending payment request and its chat timeline row atomically.

use kudicall_common::{
    Clock, ConversationId, IdempotencyKey, MessageId, Money, PaymentRequestId, UserId,
};
use kudicall_domain::messaging::{
    ChatMoneyRepository, ConversationRepository, Message, MessageBody, MessageKind,
    RequestMoneyOutcome, RequestMoneyReceipt,
};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::wallet::entity::PaymentRequest;
use kudicall_domain::wallet::port::RequestFingerprint;
use kudicall_domain::DomainError;
use std::sync::Arc;

use crate::error::UseCaseError;

/// Input for an idempotent, non-ledger payment request.
#[derive(Debug, Clone)]
pub struct RequestMoneyCommand {
    /// Authenticated requester.
    pub actor_id: UserId,
    /// Conversation receiving the request.
    pub conversation_id: ConversationId,
    /// Participant being asked to pay.
    pub payer_id: UserId,
    /// Strictly positive requested amount.
    pub amount: Money,
    /// Optional human context.
    pub note: Option<String>,
    /// Client retry key.
    pub idempotency_key: IdempotencyKey,
    /// Canonical request fingerprint.
    pub fingerprint: RequestFingerprint,
}

/// Authorizes participants and delegates the all-or-nothing write.
pub struct RequestMoney {
    conversations: Arc<dyn ConversationRepository>,
    chat_money: Arc<dyn ChatMoneyRepository>,
    clock: Arc<dyn Clock>,
    realtime: Arc<dyn RealtimePublisher>,
}

impl RequestMoney {
    /// Creates the use case.
    pub fn new(
        conversations: Arc<dyn ConversationRepository>,
        chat_money: Arc<dyn ChatMoneyRepository>,
        clock: Arc<dyn Clock>,
        realtime: Arc<dyn RealtimePublisher>,
    ) -> Self {
        Self {
            conversations,
            chat_money,
            clock,
            realtime,
        }
    }

    /// Creates or replays a pending request. No balance or ledger row changes.
    pub async fn execute(
        &self,
        command: RequestMoneyCommand,
    ) -> Result<RequestMoneyReceipt, UseCaseError> {
        self.conversations
            .find_for_participant(command.conversation_id, command.actor_id)
            .await?
            .ok_or(DomainError::ConversationNotFound)?;
        let payer_is_participant = self
            .conversations
            .list_participants(command.conversation_id)
            .await?
            .into_iter()
            .any(|participant| participant.user_id == command.payer_id);
        if !payer_is_participant {
            return Err(DomainError::ConversationNotFound.into());
        }

        let now = self.clock.now();
        let request = PaymentRequest::new(
            PaymentRequestId::generate(),
            command.actor_id,
            command.payer_id,
            command.amount,
            now,
        )?;
        let note = command
            .note
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(str::to_owned);
        if note
            .as_ref()
            .is_some_and(|value| value.chars().count() > 4096)
        {
            return Err(DomainError::InvalidMessageBody.into());
        }
        let mut message = Message::new(
            MessageId::generate(),
            command.conversation_id,
            command.actor_id,
            MessageBody::parse(&request.id.to_string())?,
            now,
        );
        message.kind = MessageKind::MoneyRequest;

        match self
            .chat_money
            .create_request(
                &request,
                &message,
                note.as_deref(),
                command.idempotency_key,
                &command.fingerprint,
            )
            .await?
        {
            RequestMoneyOutcome::Created(receipt) => {
                for user_id in [command.actor_id, command.payer_id] {
                    if let Err(error) = self
                        .realtime
                        .publish(
                            user_id,
                            RealtimeEvent::MessageSent {
                                conversation_id: receipt.message.conversation_id,
                                message_id: receipt.message.id,
                                sender_id: receipt.message.sender_id,
                            },
                        )
                        .await
                    {
                        tracing::warn!(%error, "failed to publish money-request MessageSent");
                    }
                }
                Ok(receipt)
            }
            RequestMoneyOutcome::Replayed(receipt) => Ok(receipt),
            RequestMoneyOutcome::Conflict => Err(UseCaseError::IdempotencyConflict),
        }
    }
}

//! Authorize and execute a wallet transfer in a conversation.

use std::sync::Arc;

use kudicall_common::{ConversationId, IdempotencyKey, Money, UserId};
use kudicall_domain::messaging::ConversationRepository;
use kudicall_domain::wallet::port::RequestFingerprint;
use kudicall_domain::DomainError;

use crate::error::UseCaseError;
use crate::wallet::transfer_funds::{
    TransferCommand, TransferContext, TransferFunds, TransferOutcome,
};

/// A ledger transfer whose recipient must belong to the caller's conversation.
pub struct TransferMoneyCommand {
    /// Authenticated payer.
    pub actor_id: UserId,
    /// Conversation receiving the eventual money-sent message.
    pub conversation_id: ConversationId,
    /// Participant whose wallet is credited.
    pub recipient_id: UserId,
    /// Amount and currency to move.
    pub amount: Money,
    /// Optional normalized chat context.
    pub note: Option<String>,
    /// Client-generated replay key.
    pub idempotency_key: IdempotencyKey,
    /// Canonical request identity.
    pub fingerprint: RequestFingerprint,
}

/// Checks conversation visibility for both sides before touching the ledger.
pub struct TransferMoney {
    conversations: Arc<dyn ConversationRepository>,
    transfers: Arc<TransferFunds>,
}

impl TransferMoney {
    /// Builds the use case.
    pub fn new(
        conversations: Arc<dyn ConversationRepository>,
        transfers: Arc<TransferFunds>,
    ) -> Self {
        Self {
            conversations,
            transfers,
        }
    }

    /// Executes an authorized chat transfer.
    pub async fn execute(
        &self,
        command: TransferMoneyCommand,
    ) -> Result<TransferOutcome, UseCaseError> {
        for participant in [command.actor_id, command.recipient_id] {
            if self
                .conversations
                .find_for_participant(command.conversation_id, participant)
                .await?
                .is_none()
            {
                return Err(DomainError::ConversationNotFound.into());
            }
        }

        self.transfers
            .execute(TransferCommand {
                sender: command.actor_id,
                recipient: command.recipient_id,
                amount: command.amount,
                idempotency_key: command.idempotency_key,
                fingerprint: command.fingerprint,
                context: TransferContext::Chat {
                    conversation_id: command.conversation_id,
                    note: command.note,
                },
            })
            .await
    }
}

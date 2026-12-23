//! [`AddChatRequestMessage`]: the requesting customer adds a follow-up
//! message to their own still-pending, unexpired chat request. Mirrors
//! legacy's `add_message_to_request` — vendors do not post here; their
//! first reply happens through [`crate::messaging::accept_chat_request::AcceptChatRequest`].

use std::sync::Arc;

use kudicall_common::{ChatRequestId, ChatRequestMessageId, Clock, UserId};
use kudicall_domain::messaging::{ChatRequestMessage, ChatRequestRepository, ChatRequestStatus};
use kudicall_domain::DomainError;

use crate::error::UseCaseError;

/// Appends a message to the caller's own pending chat request.
pub struct AddChatRequestMessage {
    requests: Arc<dyn ChatRequestRepository>,
    clock: Arc<dyn Clock>,
}

impl AddChatRequestMessage {
    /// Build the use case.
    pub fn new(requests: Arc<dyn ChatRequestRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { requests, clock }
    }

    /// # Errors
    /// [`DomainError::ChatRequestNotFound`] if the request does not exist,
    /// is not the caller's own, is no longer `Pending`, or has expired.
    /// `DomainError::InvalidMessageBody` if `text` is empty or too long.
    pub async fn execute(
        &self,
        request_id: ChatRequestId,
        actor_id: UserId,
        text: &str,
    ) -> Result<ChatRequestMessage, UseCaseError> {
        let now = self.clock.now();
        let request = self
            .requests
            .find_by_id(request_id)
            .await?
            .ok_or(DomainError::ChatRequestNotFound)?;

        if request.user_id != actor_id
            || request.status != ChatRequestStatus::Pending
            || request.is_expired(now)
        {
            return Err(DomainError::ChatRequestNotFound.into());
        }

        let message =
            ChatRequestMessage::new(ChatRequestMessageId::generate(), request_id, text, now)?;
        self.requests.add_message(&message).await?;
        Ok(message)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use chrono::{TimeZone, Utc};
    use kudicall_common::{KeywordId, StoreId, TestClock};
    use kudicall_domain::messaging::ChatRequest;

    use super::*;
    use crate::messaging::testing::{FakeChatRequestRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn build(request: ChatRequest) -> (AddChatRequestMessage, SharedStore) {
        let store: SharedStore = Arc::new(Mutex::new(Store {
            chat_requests: vec![request],
            ..Default::default()
        }));
        let uc = AddChatRequestMessage::new(
            Arc::new(FakeChatRequestRepository {
                store: store.clone(),
            }),
            Arc::new(TestClock::new(t0())),
        );
        (uc, store)
    }

    #[tokio::test]
    async fn the_owner_can_append_to_a_pending_request() {
        let customer = UserId::generate();
        let request = ChatRequest::new(
            ChatRequestId::generate(),
            customer,
            Some(KeywordId::generate()),
            None,
            t0() + chrono::Duration::minutes(10),
            t0(),
        )
        .unwrap();
        let request_id = request.id;
        let (uc, store) = build(request);

        uc.execute(request_id, customer, "one more thing")
            .await
            .unwrap();
        assert_eq!(store.lock().unwrap().chat_request_messages.len(), 1);
    }

    #[tokio::test]
    async fn a_stranger_is_rejected() {
        let request = ChatRequest::new(
            ChatRequestId::generate(),
            UserId::generate(),
            Some(KeywordId::generate()),
            None,
            t0() + chrono::Duration::minutes(10),
            t0(),
        )
        .unwrap();
        let request_id = request.id;
        let (uc, _store) = build(request);

        let err = uc
            .execute(request_id, UserId::generate(), "hi")
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ChatRequestNotFound)
        ));
    }

    #[tokio::test]
    async fn an_already_assigned_request_rejects_new_messages() {
        let customer = UserId::generate();
        let mut request = ChatRequest::new(
            ChatRequestId::generate(),
            customer,
            Some(KeywordId::generate()),
            None,
            t0() + chrono::Duration::minutes(10),
            t0(),
        )
        .unwrap();
        request.assign_store(StoreId::generate(), t0()).unwrap();
        let request_id = request.id;
        let (uc, _store) = build(request);

        let err = uc
            .execute(request_id, customer, "still there?")
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::ChatRequestNotFound)
        ));
    }
}

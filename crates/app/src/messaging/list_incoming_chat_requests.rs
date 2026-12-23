//! [`ListIncomingChatRequests`]: every pending chat request targeting any
//! store the caller owns or is a team member of — the preferred vendor-side
//! view, matching legacy's `list_store_requests_for_user`.

use std::sync::Arc;

use kudicall_common::{Clock, StoreId, UserId};
use kudicall_domain::messaging::{ChatRequest, ChatRequestRepository};

use crate::error::UseCaseError;

/// Lists chat requests targeting any of the caller's stores, one row per
/// `(request, targeted store)` — a request may target more than one of the
/// caller's stores.
pub struct ListIncomingChatRequests {
    requests: Arc<dyn ChatRequestRepository>,
    clock: Arc<dyn Clock>,
}

impl ListIncomingChatRequests {
    /// Build the use case.
    pub fn new(requests: Arc<dyn ChatRequestRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { requests, clock }
    }

    /// Lists pending chat requests targeting any store `user_id` owns or is
    /// on the team of.
    pub async fn execute(
        &self,
        user_id: UserId,
    ) -> Result<Vec<(ChatRequest, StoreId)>, UseCaseError> {
        Ok(self
            .requests
            .list_for_store_owner(user_id, self.clock.now())
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use chrono::{TimeZone, Utc};
    use kudicall_common::{ChatRequestId, ChatRequestTargetId, KeywordId, TestClock};
    use kudicall_domain::messaging::{ChatRequest, ChatRequestTarget};

    use super::*;
    use crate::messaging::testing::{FakeChatRequestRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    #[tokio::test]
    async fn lists_requests_targeting_the_callers_stores_only() {
        let member = UserId::generate();
        let store_id = StoreId::generate();
        let other_store_id = StoreId::generate();
        let request = ChatRequest::new(
            ChatRequestId::generate(),
            UserId::generate(),
            Some(KeywordId::generate()),
            None,
            t0() + chrono::Duration::minutes(10),
            t0(),
        )
        .unwrap();
        let other_request = ChatRequest::new(
            ChatRequestId::generate(),
            UserId::generate(),
            Some(KeywordId::generate()),
            None,
            t0() + chrono::Duration::minutes(10),
            t0(),
        )
        .unwrap();
        let store: SharedStore = Arc::new(Mutex::new(Store {
            chat_requests: vec![request.clone(), other_request.clone()],
            chat_request_targets: vec![
                ChatRequestTarget::new(
                    ChatRequestTargetId::generate(),
                    request.id,
                    store_id,
                    Default::default(),
                    t0(),
                ),
                ChatRequestTarget::new(
                    ChatRequestTargetId::generate(),
                    other_request.id,
                    other_store_id,
                    Default::default(),
                    t0(),
                ),
            ],
            store_membership: vec![(member, store_id)],
            ..Default::default()
        }));
        let uc = ListIncomingChatRequests::new(
            Arc::new(FakeChatRequestRepository {
                store: store.clone(),
            }),
            Arc::new(TestClock::new(t0())),
        );

        let rows = uc.execute(member).await.unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].0.id, request.id);
        assert_eq!(rows[0].1, store_id);
    }
}

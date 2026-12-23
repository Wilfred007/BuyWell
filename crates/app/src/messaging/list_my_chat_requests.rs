//! [`ListMyChatRequests`]: a customer's own pending, unexpired chat
//! requests.

use std::sync::Arc;

use kudicall_common::{Clock, UserId};
use kudicall_domain::messaging::{ChatRequest, ChatRequestRepository};

use crate::error::UseCaseError;

/// Lists the caller's own pending chat requests.
pub struct ListMyChatRequests {
    requests: Arc<dyn ChatRequestRepository>,
    clock: Arc<dyn Clock>,
}

impl ListMyChatRequests {
    /// Build the use case.
    pub fn new(requests: Arc<dyn ChatRequestRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { requests, clock }
    }

    /// Lists `user_id`'s own pending, unexpired chat requests.
    pub async fn execute(&self, user_id: UserId) -> Result<Vec<ChatRequest>, UseCaseError> {
        Ok(self
            .requests
            .list_for_user(user_id, self.clock.now())
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use chrono::{TimeZone, Utc};
    use kudicall_common::{ChatRequestId, KeywordId, TestClock};
    use kudicall_domain::messaging::ChatRequest;

    use super::*;
    use crate::messaging::testing::{FakeChatRequestRepository, SharedStore, Store};

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    #[tokio::test]
    async fn lists_only_the_callers_own_requests() {
        let mine = UserId::generate();
        let someone_elses = UserId::generate();
        let store: SharedStore = Arc::new(Mutex::new(Store {
            chat_requests: vec![
                ChatRequest::new(
                    ChatRequestId::generate(),
                    mine,
                    Some(KeywordId::generate()),
                    None,
                    t0() + chrono::Duration::minutes(10),
                    t0(),
                )
                .unwrap(),
                ChatRequest::new(
                    ChatRequestId::generate(),
                    someone_elses,
                    Some(KeywordId::generate()),
                    None,
                    t0() + chrono::Duration::minutes(10),
                    t0(),
                )
                .unwrap(),
            ],
            ..Default::default()
        }));
        let uc = ListMyChatRequests::new(
            Arc::new(FakeChatRequestRepository {
                store: store.clone(),
            }),
            Arc::new(TestClock::new(t0())),
        );

        let requests = uc.execute(mine).await.unwrap();
        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].user_id, mine);
    }
}

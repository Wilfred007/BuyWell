//! [`GetCallHistory`]: a user's past calls, newest first. Redefined against
//! the `calls` table (channel-scoped), not the retired session tables.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::calls::port::CallRepository;
use kudicall_domain::calls::Call;

use crate::error::UseCaseError;

/// A request for one user's call history.
pub struct GetCallHistoryQuery {
    /// Whose history to read.
    pub user_id: UserId,
    /// Maximum rows to return.
    pub limit: u32,
}

/// Lists a user's past channel-scoped calls.
pub struct GetCallHistory {
    calls: Arc<dyn CallRepository>,
}

impl GetCallHistory {
    /// Build the use case.
    pub fn new(calls: Arc<dyn CallRepository>) -> Self {
        Self { calls }
    }

    /// List calls involving `query.user_id`, newest first.
    ///
    /// # Transaction boundary
    ///
    /// This is a read-only repository call and opens no app-layer transaction.
    pub async fn execute(&self, query: GetCallHistoryQuery) -> Result<Vec<Call>, UseCaseError> {
        Ok(self
            .calls
            .list_history_for_user(query.user_id, query.limit)
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::{TimeZone, Utc};
    use kudicall_common::{CallId, StoreId, TestClock, UserId};
    use kudicall_domain::calls::{
        BulkDispatchCandidate, BulkDispatchState, BulkTarget, Call, CallType, DispatchKind,
    };

    use super::{GetCallHistory, GetCallHistoryQuery};
    use crate::calls::testing::dependencies;

    fn timestamp(seconds: i64) -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(seconds, 0).single().unwrap()
    }

    fn call(caller_id: UserId, dispatch: DispatchKind, created_at: chrono::DateTime<Utc>) -> Call {
        Call::new(
            CallId::generate(),
            caller_id,
            dispatch,
            CallType::Audio,
            uuid::Uuid::new_v4().to_string(),
            created_at,
        )
    }

    #[tokio::test]
    async fn returns_a_users_calls_newest_first() {
        let user_id = UserId::generate();
        let other_user_id = UserId::generate();
        let direct = call(
            other_user_id,
            DispatchKind::Direct {
                callee_user_id: user_id,
            },
            timestamp(1_700_000_001),
        );
        let fanout = call(
            other_user_id,
            DispatchKind::StoreFanout {
                store_id: StoreId::generate(),
                callee_user_id: user_id,
            },
            timestamp(1_700_000_002),
        );
        let bulk = call(
            user_id,
            DispatchKind::Bulk {
                target: BulkTarget::Category(41),
                state: BulkDispatchState {
                    queue: vec![BulkDispatchCandidate {
                        store_id: StoreId::generate(),
                        user_ids: vec![other_user_id],
                        relevance_score: rust_decimal::Decimal::ZERO,
                        outcome: None,
                        ring_started_at: None,
                        ring_ended_at: None,
                    }],
                    current_attempt_index: 0,
                },
            },
            timestamp(1_700_000_003),
        );
        let clock = Arc::new(TestClock::new(timestamp(1_700_000_010)));
        let (deps, _state) = dependencies(clock);
        deps.calls
            .create_batch(&[direct.clone(), bulk.clone(), fanout.clone()])
            .await
            .unwrap();
        let use_case = GetCallHistory::new(deps.calls);

        let result = use_case
            .execute(GetCallHistoryQuery { user_id, limit: 10 })
            .await
            .unwrap();

        assert_eq!(
            result.iter().map(|call| call.id).collect::<Vec<_>>(),
            [bulk.id, fanout.id, direct.id]
        );
    }

    #[tokio::test]
    async fn respects_the_limit() {
        let user_id = UserId::generate();
        let other_user_id = UserId::generate();
        let older = call(
            user_id,
            DispatchKind::Direct {
                callee_user_id: other_user_id,
            },
            timestamp(1_700_000_001),
        );
        let newer = call(
            user_id,
            DispatchKind::Direct {
                callee_user_id: other_user_id,
            },
            timestamp(1_700_000_002),
        );
        let clock = Arc::new(TestClock::new(timestamp(1_700_000_010)));
        let (deps, _state) = dependencies(clock);
        deps.calls
            .create_batch(&[older, newer.clone()])
            .await
            .unwrap();
        let use_case = GetCallHistory::new(deps.calls);

        let result = use_case
            .execute(GetCallHistoryQuery { user_id, limit: 1 })
            .await
            .unwrap();

        assert_eq!(result.len(), 1);
        assert_eq!(result[0].id, newer.id);
    }
}

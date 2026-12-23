//! [`GetCallSession`]: one channel-scoped call from the acting user's perspective.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::calls::port::{CallRepository, SfuProvider};
use kudicall_domain::calls::{Call, CallStatus, DispatchKind};
use kudicall_domain::error::DomainError;

use crate::error::UseCaseError;

/// A request for one call's current state.
pub struct GetCallSessionQuery {
    /// A call id or channel id.
    pub id: String,
    /// Who is asking.
    pub requesting_user_id: UserId,
}

/// One call's state from the requester's perspective.
pub struct CallSessionView {
    /// The requester's row for fan-out, or the channel's sole row otherwise.
    pub call: Call,
    /// A fresh room token when the accepted callee asks.
    pub livekit_token: Option<String>,
    /// The SFU URL, under the same condition as `livekit_token`.
    pub server_url: Option<String>,
}

/// Reads one call's current channel-scoped state.
pub struct GetCallSession {
    calls: Arc<dyn CallRepository>,
    sfu: Arc<dyn SfuProvider>,
}

impl GetCallSession {
    /// Build the use case.
    pub fn new(calls: Arc<dyn CallRepository>, sfu: Arc<dyn SfuProvider>) -> Self {
        Self { calls, sfu }
    }

    /// Read `query.id` from `query.requesting_user_id`'s perspective.
    ///
    /// # Transaction boundary
    ///
    /// The channel reads complete before the optional SFU token mint. This
    /// use case opens no app-layer database transaction.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::CallNotFound`] when the id cannot resolve or
    /// its channel has no rows, and [`UseCaseError::NotACallParticipant`]
    /// when the requester is neither the caller nor a callee on the channel.
    pub async fn execute(
        &self,
        query: GetCallSessionQuery,
    ) -> Result<CallSessionView, UseCaseError> {
        let channel_id = self
            .calls
            .resolve_channel_id(&query.id)
            .await?
            .ok_or(DomainError::CallNotFound)?;
        let calls = self.calls.find_by_channel_id(&channel_id).await?;
        let is_caller =
            calls.first().ok_or(DomainError::CallNotFound)?.caller_id == query.requesting_user_id;
        let call = if is_caller {
            calls.into_iter().next().ok_or(DomainError::CallNotFound)?
        } else {
            calls
                .into_iter()
                .find(|call| match &call.dispatch {
                    DispatchKind::Direct { callee_user_id }
                    | DispatchKind::StoreFanout { callee_user_id, .. } => {
                        *callee_user_id == query.requesting_user_id
                    }
                    DispatchKind::Bulk { state, .. } => state
                        .queue
                        .iter()
                        .any(|candidate| candidate.user_ids.contains(&query.requesting_user_id)),
                    DispatchKind::Routed => false,
                })
                .ok_or(UseCaseError::NotACallParticipant)?
        };
        let is_accepted_callee = !is_caller && call.status == CallStatus::Accepted;
        let (livekit_token, server_url) = if is_accepted_callee {
            let token = self
                .sfu
                .mint_room_token(&query.requesting_user_id.to_string(), &channel_id)
                .await?;
            (Some(token), Some(self.sfu.server_url()))
        } else {
            (None, None)
        };

        Ok(CallSessionView {
            call,
            livekit_token,
            server_url,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::{TimeZone, Utc};
    use kudicall_common::{CallId, StoreId, TestClock, UserId};
    use kudicall_domain::calls::{
        BulkDispatchCandidate, BulkDispatchOutcome, BulkDispatchState, BulkTarget, Call, CallType,
        DispatchKind,
    };

    use super::{GetCallSession, GetCallSessionQuery};
    use crate::calls::testing::dependencies;

    fn timestamp(seconds: i64) -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(seconds, 0).single().unwrap()
    }

    fn direct_call(caller_id: UserId, callee_user_id: UserId) -> Call {
        Call::new(
            CallId::generate(),
            caller_id,
            DispatchKind::Direct { callee_user_id },
            CallType::Audio,
            "channel-1".to_string(),
            timestamp(1_700_000_000),
        )
    }

    fn fanout_call(caller_id: UserId, callee_user_id: UserId) -> Call {
        Call::new(
            CallId::generate(),
            caller_id,
            DispatchKind::StoreFanout {
                store_id: StoreId::generate(),
                callee_user_id,
            },
            CallType::Audio,
            "channel-1".to_string(),
            timestamp(1_700_000_000),
        )
    }

    fn bulk_call(caller_id: UserId, candidate_user_id: UserId) -> Call {
        Call::new(
            CallId::generate(),
            caller_id,
            DispatchKind::Bulk {
                target: BulkTarget::Category(41),
                state: BulkDispatchState {
                    queue: vec![BulkDispatchCandidate {
                        store_id: StoreId::generate(),
                        user_ids: vec![candidate_user_id],
                        relevance_score: rust_decimal::Decimal::ZERO,
                        outcome: None,
                        ring_started_at: None,
                        ring_ended_at: None,
                    }],
                    current_attempt_index: 0,
                },
            },
            CallType::Audio,
            "channel-1".to_string(),
            timestamp(1_700_000_000),
        )
    }

    fn clock() -> Arc<TestClock> {
        Arc::new(TestClock::new(timestamp(1_700_000_010)))
    }

    #[tokio::test]
    async fn the_caller_sees_their_own_row() {
        let caller_id = UserId::generate();
        let first = fanout_call(caller_id, UserId::generate());
        let second = fanout_call(caller_id, UserId::generate());
        let (deps, _state) = dependencies(clock());
        deps.calls
            .create_batch(&[first.clone(), second])
            .await
            .unwrap();
        let use_case = GetCallSession::new(deps.calls, deps.sfu);

        let result = use_case
            .execute(GetCallSessionQuery {
                id: first.channel_id.clone(),
                requesting_user_id: caller_id,
            })
            .await
            .unwrap();

        assert_eq!(result.call.id, first.id);
        assert_eq!(result.livekit_token, None);
        assert_eq!(result.server_url, None);
    }

    #[tokio::test]
    async fn a_non_participant_is_refused() {
        let call = direct_call(UserId::generate(), UserId::generate());
        let (deps, _state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let use_case = GetCallSession::new(deps.calls, deps.sfu);

        let error = use_case
            .execute(GetCallSessionQuery {
                id: call.channel_id,
                requesting_user_id: UserId::generate(),
            })
            .await
            .err()
            .unwrap();

        assert!(matches!(
            error,
            crate::error::UseCaseError::NotACallParticipant
        ));
    }

    #[tokio::test]
    async fn a_fan_out_callee_sees_only_their_own_row_not_siblings() {
        let caller_id = UserId::generate();
        let callee_id = UserId::generate();
        let sibling = fanout_call(caller_id, UserId::generate());
        let own = fanout_call(caller_id, callee_id);
        let (deps, _state) = dependencies(clock());
        deps.calls
            .create_batch(&[sibling, own.clone()])
            .await
            .unwrap();
        let use_case = GetCallSession::new(deps.calls, deps.sfu);

        let result = use_case
            .execute(GetCallSessionQuery {
                id: own.channel_id.clone(),
                requesting_user_id: callee_id,
            })
            .await
            .unwrap();

        assert_eq!(result.call.id, own.id);
    }

    #[tokio::test]
    async fn a_bulk_callee_sees_the_channel_row() {
        let callee_id = UserId::generate();
        let call = bulk_call(UserId::generate(), callee_id);
        let (deps, _state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let use_case = GetCallSession::new(deps.calls, deps.sfu);

        let result = use_case
            .execute(GetCallSessionQuery {
                id: call.channel_id.clone(),
                requesting_user_id: callee_id,
            })
            .await
            .unwrap();

        assert_eq!(result.call.id, call.id);
    }

    #[tokio::test]
    async fn an_accepted_callee_gets_a_livekit_token() {
        let callee_id = UserId::generate();
        let mut call = bulk_call(UserId::generate(), callee_id);
        call.accept(timestamp(1_700_000_005)).unwrap();
        let DispatchKind::Bulk { state, .. } = &mut call.dispatch else {
            unreachable!("fixture is a bulk call");
        };
        state.queue[0].outcome = Some(BulkDispatchOutcome::Accepted);
        let (deps, state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let use_case = GetCallSession::new(deps.calls, deps.sfu);

        let result = use_case
            .execute(GetCallSessionQuery {
                id: call.channel_id.clone(),
                requesting_user_id: callee_id,
            })
            .await
            .unwrap();

        assert_eq!(
            result.livekit_token,
            Some(format!("token:{callee_id}:{}", call.channel_id))
        );
        assert_eq!(result.server_url, Some("wss://sfu.test".to_string()));
        assert_eq!(
            *state.sfu_token_mints.lock().unwrap(),
            [(callee_id.to_string(), call.channel_id)]
        );
    }

    #[tokio::test]
    async fn a_still_ringing_callee_gets_no_token() {
        let callee_id = UserId::generate();
        let call = direct_call(UserId::generate(), callee_id);
        let (deps, state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let use_case = GetCallSession::new(deps.calls, deps.sfu);

        let result = use_case
            .execute(GetCallSessionQuery {
                id: call.channel_id,
                requesting_user_id: callee_id,
            })
            .await
            .unwrap();

        assert_eq!(result.livekit_token, None);
        assert_eq!(result.server_url, None);
        assert!(state.sfu_token_mints.lock().unwrap().is_empty());
    }
}

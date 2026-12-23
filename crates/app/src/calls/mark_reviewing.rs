//! [`MarkReviewing`]: acknowledge that a bulk candidate opened the incoming-call screen.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::calls::port::{
    BulkDispatchSignal, BulkDispatchSignalRegistry, CallRepository,
};
use kudicall_domain::calls::DispatchKind;
use kudicall_domain::error::DomainError;

use crate::error::UseCaseError;

/// A request to mark a bulk call as being reviewed.
pub struct MarkReviewingCommand {
    /// A channel id or call id.
    pub id: String,
    /// The candidate reviewing the call.
    pub reviewing_user_id: UserId,
}

/// Sends the UI-only reviewing signal for an active bulk candidate.
pub struct MarkReviewing {
    calls: Arc<dyn CallRepository>,
    signals: Arc<dyn BulkDispatchSignalRegistry>,
}

impl MarkReviewing {
    /// Build the use case.
    pub fn new(
        calls: Arc<dyn CallRepository>,
        signals: Arc<dyn BulkDispatchSignalRegistry>,
    ) -> Self {
        Self { calls, signals }
    }

    /// Acknowledge that the requested candidate is reviewing the call.
    ///
    /// # Transaction boundary
    ///
    /// This use case performs no transaction. It reads the current bulk
    /// candidate and sends an in-process dispatch signal when the actor is
    /// still current.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::CallNotFound`] when the id cannot be resolved.
    pub async fn execute(&self, cmd: MarkReviewingCommand) -> Result<(), UseCaseError> {
        let channel_id = self
            .calls
            .resolve_channel_id(&cmd.id)
            .await?
            .ok_or(DomainError::CallNotFound)?;
        let calls = self.calls.find_by_channel_id(&channel_id).await?;
        let Some(state) = calls.iter().find_map(|call| match &call.dispatch {
            DispatchKind::Bulk { state, .. } => Some(state),
            DispatchKind::Direct { .. }
            | DispatchKind::StoreFanout { .. }
            | DispatchKind::Routed => None,
        }) else {
            return Ok(());
        };
        let is_current = state
            .current()
            .is_some_and(|candidate| candidate.user_ids.contains(&cmd.reviewing_user_id));
        if is_current {
            self.signals
                .signal(&channel_id, BulkDispatchSignal::Reviewing)
                .await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::{TimeZone, Utc};
    use kudicall_common::{CallId, Clock, StoreId, TestClock, UserId};
    use kudicall_domain::calls::port::{BulkDispatchSignal, BulkDispatchSignalRegistry};
    use kudicall_domain::calls::{
        BulkDispatchCandidate, BulkDispatchState, BulkTarget, Call, CallType, DispatchKind,
    };

    use super::{MarkReviewing, MarkReviewingCommand};
    use crate::calls::testing::{dependencies, FakeBulkDispatchSignalRegistry};

    fn clock() -> Arc<TestClock> {
        Arc::new(TestClock::new(
            Utc.timestamp_opt(1_700_000_000, 0).single().unwrap(),
        ))
    }

    fn direct_call(callee_user_id: UserId) -> Call {
        Call::new(
            CallId::generate(),
            UserId::generate(),
            DispatchKind::Direct { callee_user_id },
            CallType::Audio,
            "channel-1".to_string(),
            clock().now(),
        )
    }

    fn bulk_call(current_user_id: UserId) -> Call {
        Call::new(
            CallId::generate(),
            UserId::generate(),
            DispatchKind::Bulk {
                target: BulkTarget::Category(41),
                state: BulkDispatchState {
                    queue: vec![BulkDispatchCandidate {
                        store_id: StoreId::generate(),
                        user_ids: vec![current_user_id],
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
            clock().now(),
        )
    }

    #[tokio::test]
    async fn reviewing_the_current_bulk_candidate_signals_the_registry() {
        let candidate_id = UserId::generate();
        let call = bulk_call(candidate_id);
        let (deps, _state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let signals = Arc::new(FakeBulkDispatchSignalRegistry::default());
        signals.register(&call.channel_id).await.unwrap();
        let use_case = MarkReviewing::new(deps.calls, signals.clone());

        use_case
            .execute(MarkReviewingCommand {
                id: call.channel_id.clone(),
                reviewing_user_id: candidate_id,
            })
            .await
            .unwrap();

        assert_eq!(
            signals.recorded_signals(),
            [(call.channel_id, BulkDispatchSignal::Reviewing)]
        );
    }

    #[tokio::test]
    async fn reviewing_a_stale_candidate_is_a_silent_no_op() {
        let call = bulk_call(UserId::generate());
        let (deps, _state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let signals = Arc::new(FakeBulkDispatchSignalRegistry::default());
        signals.register(&call.channel_id).await.unwrap();
        let use_case = MarkReviewing::new(deps.calls, signals.clone());

        use_case
            .execute(MarkReviewingCommand {
                id: call.channel_id,
                reviewing_user_id: UserId::generate(),
            })
            .await
            .unwrap();

        assert!(signals.recorded_signals().is_empty());
    }

    #[tokio::test]
    async fn reviewing_a_direct_call_is_a_silent_no_op() {
        let call = direct_call(UserId::generate());
        let (deps, _state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let signals = Arc::new(FakeBulkDispatchSignalRegistry::default());
        let use_case = MarkReviewing::new(deps.calls, signals.clone());

        use_case
            .execute(MarkReviewingCommand {
                id: call.channel_id,
                reviewing_user_id: UserId::generate(),
            })
            .await
            .unwrap();

        assert!(signals.recorded_signals().is_empty());
    }
}

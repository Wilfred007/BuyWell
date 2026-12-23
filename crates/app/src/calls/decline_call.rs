//! [`DeclineCall`]: decline a ringing direct, store-fanout, or bulk call.

use std::sync::Arc;

use kudicall_common::{Clock, UserId};
use kudicall_domain::calls::port::{
    BulkDispatchSignal, BulkDispatchSignalRegistry, CallRepository, DeclineAttemptOutcome,
};
use kudicall_domain::calls::DispatchKind;
use kudicall_domain::error::DomainError;
use kudicall_domain::realtime::RealtimePublisher;

use crate::error::UseCaseError;

/// A request to decline a call.
pub struct DeclineCallCommand {
    /// A channel id or call id.
    pub id: String,
    /// The callee declining the call.
    pub declining_user_id: UserId,
    /// A structured decline reason.
    pub reason: Option<String>,
    /// Free text supplied when the structured reason is `other`.
    pub other_reason: Option<String>,
}

/// Coordinates a callee's decline with atomic call persistence.
pub struct DeclineCall {
    calls: Arc<dyn CallRepository>,
    signals: Arc<dyn BulkDispatchSignalRegistry>,
    realtime: Arc<dyn RealtimePublisher>,
    clock: Arc<dyn Clock>,
}

impl DeclineCall {
    /// Build the use case.
    pub fn new(
        calls: Arc<dyn CallRepository>,
        signals: Arc<dyn BulkDispatchSignalRegistry>,
        realtime: Arc<dyn RealtimePublisher>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            calls,
            signals,
            realtime,
            clock,
        }
    }

    /// Decline on behalf of the requested callee.
    ///
    /// # Transaction boundary
    ///
    /// The repository atomically classifies and applies direct/fan-out
    /// declines. Realtime publication happens afterwards and only when the
    /// atomic outcome says every recipient has declined.
    ///
    /// # Errors
    ///
    /// Returns a structured use-case or domain error when the decline cannot
    /// be applied.
    pub async fn execute(&self, cmd: DeclineCallCommand) -> Result<(), UseCaseError> {
        let channel_id = self
            .calls
            .resolve_channel_id(&cmd.id)
            .await?
            .ok_or(DomainError::CallNotFound)?;
        let calls = self.calls.find_by_channel_id(&channel_id).await?;
        if calls.is_empty() {
            return Err(DomainError::CallNotFound.into());
        }

        if let Some(state) = calls.iter().find_map(|call| match &call.dispatch {
            DispatchKind::Bulk { state, .. } => Some(state),
            DispatchKind::Direct { .. }
            | DispatchKind::StoreFanout { .. }
            | DispatchKind::Routed => None,
        }) {
            let is_current = state
                .current()
                .is_some_and(|candidate| candidate.user_ids.contains(&cmd.declining_user_id));
            if !is_current {
                return Err(UseCaseError::StaleDispatchAttempt);
            }
            self.signals
                .signal(&channel_id, BulkDispatchSignal::Declined)
                .await?;
            return Ok(());
        }

        let caller_id = calls
            .iter()
            .find(|call| call.dispatch_callee() == Some(cmd.declining_user_id))
            .map(|call| call.caller_id)
            .ok_or(UseCaseError::NotACallParticipant)?;
        let outcome = self
            .calls
            .try_decline(
                &channel_id,
                cmd.declining_user_id,
                cmd.reason.clone(),
                cmd.other_reason,
                self.clock.now(),
            )
            .await?;

        match outcome {
            DeclineAttemptOutcome::Declined {
                all_declined: false,
            } => Ok(()),
            DeclineAttemptOutcome::Declined { all_declined: true } => {
                if let Err(error) = self
                    .realtime
                    .publish(
                        caller_id,
                        kudicall_domain::realtime::RealtimeEvent::CallDeclined {
                            channel_id,
                            declined_by: cmd.declining_user_id,
                            reason: cmd.reason,
                        },
                    )
                    .await
                {
                    tracing::warn!(%error, "failed to publish call-declined event");
                }
                Ok(())
            }
            DeclineAttemptOutcome::Accepted { call } | DeclineAttemptOutcome::Terminal { call } => {
                Err(UseCaseError::CallAlreadyTerminal {
                    status: call.status,
                })
            }
            DeclineAttemptOutcome::LostRace { accepted_by } => {
                Err(UseCaseError::AcceptRaceLost { accepted_by })
            }
            DeclineAttemptOutcome::NotFound => Err(DomainError::CallNotFound.into()),
        }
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
    use kudicall_domain::realtime::RealtimeEvent;

    use super::{DeclineCall, DeclineCallCommand};
    use crate::calls::testing::{dependencies, FakeBulkDispatchSignalRegistry};
    use crate::error::UseCaseError;

    fn clock() -> Arc<TestClock> {
        Arc::new(TestClock::new(
            Utc.timestamp_opt(1_700_000_000, 0).single().unwrap(),
        ))
    }

    fn direct_call(caller_id: UserId, callee_user_id: UserId) -> Call {
        Call::new(
            CallId::generate(),
            caller_id,
            DispatchKind::Direct { callee_user_id },
            CallType::Audio,
            "channel-1".to_string(),
            clock().now(),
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
            clock().now(),
        )
    }

    fn bulk_call(caller_id: UserId, current_user_id: UserId) -> Call {
        Call::new(
            CallId::generate(),
            caller_id,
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

    fn command(user_id: UserId) -> DeclineCallCommand {
        DeclineCallCommand {
            id: "channel-1".to_string(),
            declining_user_id: user_id,
            reason: Some("busy".to_string()),
            other_reason: None,
        }
    }

    #[tokio::test]
    async fn a_lone_decline_on_a_direct_call_notifies_the_caller() {
        let caller_id = UserId::generate();
        let callee_id = UserId::generate();
        let call = direct_call(caller_id, callee_id);
        let (deps, state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let use_case = DeclineCall::new(
            deps.calls,
            Arc::new(FakeBulkDispatchSignalRegistry::default()),
            deps.realtime,
            deps.clock,
        );

        use_case.execute(command(callee_id)).await.unwrap();

        assert!(state
            .realtime
            .lock()
            .unwrap()
            .iter()
            .any(|(recipient, event)| {
                *recipient == caller_id
                    && matches!(
                        event,
                        RealtimeEvent::CallDeclined {
                            declined_by,
                            reason: Some(reason),
                            ..
                        } if *declined_by == callee_id && reason == "busy"
                    )
            }));
    }

    #[tokio::test]
    async fn one_of_two_fan_out_declines_does_not_yet_notify_the_caller() {
        let caller_id = UserId::generate();
        let first = UserId::generate();
        let second = UserId::generate();
        let (deps, state) = dependencies(clock());
        deps.calls
            .create_batch(&[
                fanout_call(caller_id, first),
                fanout_call(caller_id, second),
            ])
            .await
            .unwrap();
        let use_case = DeclineCall::new(
            deps.calls,
            Arc::new(FakeBulkDispatchSignalRegistry::default()),
            deps.realtime,
            deps.clock,
        );

        use_case.execute(command(first)).await.unwrap();

        assert!(state.realtime.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_last_fan_out_decline_notifies_the_caller() {
        let caller_id = UserId::generate();
        let first = UserId::generate();
        let second = UserId::generate();
        let (deps, state) = dependencies(clock());
        deps.calls
            .create_batch(&[
                fanout_call(caller_id, first),
                fanout_call(caller_id, second),
            ])
            .await
            .unwrap();
        let use_case = DeclineCall::new(
            deps.calls,
            Arc::new(FakeBulkDispatchSignalRegistry::default()),
            deps.realtime,
            deps.clock,
        );
        use_case.execute(command(first)).await.unwrap();

        use_case.execute(command(second)).await.unwrap();

        assert_eq!(state.realtime.lock().unwrap().len(), 1);
        assert!(matches!(
            &state.realtime.lock().unwrap()[0],
            (recipient, RealtimeEvent::CallDeclined { declined_by, .. })
                if *recipient == caller_id && *declined_by == second
        ));
    }

    #[tokio::test]
    async fn a_bulk_decline_from_the_current_candidate_signals_the_registry() {
        let candidate_id = UserId::generate();
        let call = bulk_call(UserId::generate(), candidate_id);
        let (deps, _state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let signals = Arc::new(FakeBulkDispatchSignalRegistry::default());
        signals.register(&call.channel_id).await.unwrap();
        let use_case = DeclineCall::new(deps.calls, signals.clone(), deps.realtime, deps.clock);

        use_case.execute(command(candidate_id)).await.unwrap();

        assert_eq!(
            signals.recorded_signals(),
            [(call.channel_id, BulkDispatchSignal::Declined)]
        );
    }

    #[tokio::test]
    async fn a_bulk_decline_from_a_stale_candidate_is_refused() {
        let call = bulk_call(UserId::generate(), UserId::generate());
        let stale_id = UserId::generate();
        let (deps, _state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let signals = Arc::new(FakeBulkDispatchSignalRegistry::default());
        signals.register(&call.channel_id).await.unwrap();
        let use_case = DeclineCall::new(deps.calls, signals.clone(), deps.realtime, deps.clock);

        let error = use_case.execute(command(stale_id)).await.unwrap_err();

        assert!(matches!(error, UseCaseError::StaleDispatchAttempt));
        assert!(signals.recorded_signals().is_empty());
    }

    #[tokio::test]
    async fn declining_after_another_recipient_accepts_reports_the_lost_race() {
        let caller_id = UserId::generate();
        let winner = UserId::generate();
        let loser = UserId::generate();
        let (deps, _state) = dependencies(clock());
        deps.calls
            .create_batch(&[
                fanout_call(caller_id, winner),
                fanout_call(caller_id, loser),
            ])
            .await
            .unwrap();
        deps.calls
            .try_accept("channel-1", winner, clock().now())
            .await
            .unwrap();
        let use_case = DeclineCall::new(
            deps.calls,
            Arc::new(FakeBulkDispatchSignalRegistry::default()),
            deps.realtime,
            deps.clock,
        );

        let error = use_case.execute(command(loser)).await.unwrap_err();

        assert!(
            matches!(error, UseCaseError::AcceptRaceLost { accepted_by } if accepted_by == winner)
        );
    }

    #[tokio::test]
    async fn declining_an_already_declined_call_reports_its_terminal_status() {
        let callee_id = UserId::generate();
        let mut call = direct_call(UserId::generate(), callee_id);
        call.decline(None, None, clock().now()).unwrap();
        let (deps, _state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let use_case = DeclineCall::new(
            deps.calls,
            Arc::new(FakeBulkDispatchSignalRegistry::default()),
            deps.realtime,
            deps.clock,
        );

        let error = use_case.execute(command(callee_id)).await.unwrap_err();

        assert!(matches!(
            error,
            UseCaseError::CallAlreadyTerminal {
                status: kudicall_domain::calls::CallStatus::Declined
            }
        ));
    }

    #[tokio::test]
    async fn declining_an_unknown_id_returns_call_not_found() {
        let (deps, _state) = dependencies(clock());
        let use_case = DeclineCall::new(
            deps.calls,
            Arc::new(FakeBulkDispatchSignalRegistry::default()),
            deps.realtime,
            deps.clock,
        );

        let error = use_case
            .execute(DeclineCallCommand {
                id: "missing".to_string(),
                declining_user_id: UserId::generate(),
                reason: None,
                other_reason: None,
            })
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            UseCaseError::Domain(kudicall_domain::error::DomainError::CallNotFound)
        ));
    }
}

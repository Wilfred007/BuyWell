//! [`EndCall`]: terminate the live state of a call channel.
//!
//! This ports only the legacy end-call state machine and participant-scoped
//! notifications. Legacy room-participant cleanup is intentionally excluded.
//! Dequeuing the next queued caller remains deferred to B3.

use std::sync::Arc;

use kudicall_common::{Clock, UserId};
use kudicall_domain::calls::port::{
    BulkDispatchSignal, BulkDispatchSignalRegistry, CallRepository, TerminateChannelOutcome,
};
use kudicall_domain::calls::{CallStatus, DispatchKind};
use kudicall_domain::error::DomainError;
use kudicall_domain::promotion::ActivityActionType;
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};

use crate::error::UseCaseError;
use crate::promotion::RecordActivityEvent;

/// A request to end a call.
pub struct EndCallCommand {
    /// A channel id or call id.
    pub id: String,
    /// The participant ending the call.
    pub ended_by: UserId,
}

/// The terminal state produced by ending a call.
#[derive(Debug, PartialEq, Eq)]
pub struct EndCallReceipt {
    /// `Ended` for an accepted call, otherwise `Missed`.
    pub status: CallStatus,
    /// When the call ended.
    pub ended_at: chrono::DateTime<chrono::Utc>,
    /// How long an accepted call lasted.
    pub duration_seconds: Option<i32>,
}

/// Ends a call on behalf of its caller or accepted callee.
pub struct EndCall {
    calls: Arc<dyn CallRepository>,
    signals: Arc<dyn BulkDispatchSignalRegistry>,
    realtime: Arc<dyn RealtimePublisher>,
    clock: Arc<dyn Clock>,
    activity: Option<Arc<RecordActivityEvent>>,
}

impl EndCall {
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
            activity: None,
        }
    }

    /// Also record a `CallConnected` activity event for both participants
    /// whenever a call actually ends `Ended` (accepted then concluded),
    /// not merely `Missed`/`Declined`. Additive and optional so existing
    /// callers/tests are unaffected until a composition root opts in.
    pub fn with_activity_tracking(mut self, activity: Arc<RecordActivityEvent>) -> Self {
        self.activity = Some(activity);
        self
    }

    /// End the call resolved by `cmd.id`.
    ///
    /// # Transaction boundary
    ///
    /// For direct and fan-out calls, the repository atomically classifies and
    /// terminates every live row on the channel. Active bulk dispatches are
    /// handed back to their owning runner through its signal registry.
    /// Realtime notifications run after direct termination and do not roll
    /// back the terminal state if publication fails.
    ///
    /// # Errors
    ///
    /// Returns [`DomainError::CallNotFound`] when the id cannot resolve,
    /// [`UseCaseError::NotACallParticipant`] when the actor is outside the
    /// channel, or [`UseCaseError::CallAlreadyTerminal`] when no row remains
    /// live.
    pub async fn execute(&self, cmd: EndCallCommand) -> Result<EndCallReceipt, UseCaseError> {
        let channel_id = self
            .calls
            .resolve_channel_id(&cmd.id)
            .await?
            .ok_or(DomainError::CallNotFound)?;
        let calls = self.calls.find_by_channel_id(&channel_id).await?;
        let first = calls.first().ok_or(DomainError::CallNotFound)?;
        let caller_id = first.caller_id;
        let was_accepted = calls.iter().any(|call| call.status == CallStatus::Accepted);
        if let Some(_state) = calls.iter().find_map(|call| match &call.dispatch {
            DispatchKind::Bulk { state, .. } => Some(state),
            DispatchKind::Direct { .. }
            | DispatchKind::StoreFanout { .. }
            | DispatchKind::Routed => None,
        }) {
            if cmd.ended_by != caller_id {
                return Err(UseCaseError::NotACallParticipant);
            }
            let ended_at = self.clock.now();
            self.signals
                .signal(&channel_id, BulkDispatchSignal::CallerHungUp)
                .await?;
            return Ok(EndCallReceipt {
                status: if was_accepted {
                    CallStatus::Ended
                } else {
                    CallStatus::Missed
                },
                ended_at,
                duration_seconds: None,
            });
        }
        let is_callee = calls
            .iter()
            .any(|call| call.dispatch_callee() == Some(cmd.ended_by));
        if cmd.ended_by != caller_id && !is_callee {
            return Err(UseCaseError::NotACallParticipant);
        }
        let outcome = self
            .calls
            .terminate_channel(&channel_id, cmd.ended_by, self.clock.now())
            .await?;
        let (status, ended_at, duration_seconds) = match outcome {
            TerminateChannelOutcome::Terminated {
                status,
                ended_at,
                duration_seconds,
                ..
            } => (status, ended_at, duration_seconds),
            TerminateChannelOutcome::AlreadyTerminal { status, .. } => {
                return Err(UseCaseError::CallAlreadyTerminal { status });
            }
            TerminateChannelOutcome::NotFound => return Err(DomainError::CallNotFound.into()),
        };

        let other_participants: Vec<UserId> = if was_accepted {
            if cmd.ended_by == caller_id {
                calls
                    .iter()
                    .find(|call| call.status == CallStatus::Accepted)
                    .and_then(|call| call.dispatch_callee())
                    .into_iter()
                    .collect()
            } else {
                vec![caller_id]
            }
        } else {
            calls
                .iter()
                .filter_map(|call| call.dispatch_callee())
                .filter(|participant| *participant != cmd.ended_by)
                .collect()
        };

        if status == CallStatus::Ended {
            if let Some(activity) = &self.activity {
                activity
                    .record(cmd.ended_by, ActivityActionType::CallConnected)
                    .await;
                for participant in &other_participants {
                    activity
                        .record(*participant, ActivityActionType::CallConnected)
                        .await;
                }
            }
        }

        for participant in other_participants {
            if let Err(error) = self
                .realtime
                .publish(
                    participant,
                    RealtimeEvent::CallEnded {
                        channel_id: channel_id.clone(),
                        ended_by: Some(cmd.ended_by),
                        reason: None,
                    },
                )
                .await
            {
                tracing::warn!(%error, "failed to publish call-ended event");
            }
        }

        Ok(EndCallReceipt {
            status,
            ended_at,
            duration_seconds,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::{TimeZone, Utc};
    use kudicall_common::{CallId, StoreId, TestClock, UserId};
    use kudicall_domain::calls::port::{BulkDispatchSignal, BulkDispatchSignalRegistry};
    use kudicall_domain::calls::{
        BulkDispatchCandidate, BulkDispatchState, BulkTarget, Call, CallStatus, CallType,
        DispatchKind,
    };
    use kudicall_domain::realtime::RealtimeEvent;

    use super::{EndCall, EndCallCommand};
    use crate::calls::testing::{dependencies, FakeBulkDispatchSignalRegistry};
    use crate::error::UseCaseError;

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

    fn bulk_call(caller_id: UserId) -> Call {
        Call::new(
            CallId::generate(),
            caller_id,
            DispatchKind::Bulk {
                target: BulkTarget::Category(41),
                state: BulkDispatchState {
                    queue: vec![BulkDispatchCandidate {
                        store_id: StoreId::generate(),
                        user_ids: vec![UserId::generate()],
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

    #[tokio::test]
    async fn ending_a_bulk_call_as_caller_signals_without_terminating_directly() {
        let caller_id = UserId::generate();
        let call = bulk_call(caller_id);
        let clock = Arc::new(TestClock::new(timestamp(1_700_000_040)));
        let (deps, _state) = dependencies(clock);
        deps.calls.create(&call).await.unwrap();
        let signals = Arc::new(FakeBulkDispatchSignalRegistry::default());
        signals.register(&call.channel_id).await.unwrap();
        let use_case = EndCall::new(
            deps.calls.clone(),
            signals.clone(),
            deps.realtime,
            deps.clock,
        );

        use_case
            .execute(EndCallCommand {
                id: call.channel_id.clone(),
                ended_by: caller_id,
            })
            .await
            .unwrap();

        assert_eq!(
            signals.recorded_signals(),
            [(call.channel_id.clone(), BulkDispatchSignal::CallerHungUp)]
        );
        assert_eq!(
            deps.calls
                .find_by_channel_id(&call.channel_id)
                .await
                .unwrap()[0]
                .status,
            CallStatus::Ringing
        );
    }

    #[tokio::test]
    async fn ending_an_accepted_call_computes_duration_and_notifies_the_other_side() {
        let caller_id = UserId::generate();
        let callee_id = UserId::generate();
        let losing_callee = UserId::generate();
        let call = fanout_call(caller_id, callee_id);
        let losing_call = fanout_call(caller_id, losing_callee);
        let clock = Arc::new(TestClock::new(timestamp(1_700_000_040)));
        let (deps, state) = dependencies(clock);
        deps.calls
            .create_batch(&[call.clone(), losing_call])
            .await
            .unwrap();
        deps.calls
            .try_accept(&call.channel_id, callee_id, timestamp(1_700_000_010))
            .await
            .unwrap();
        let use_case = EndCall::new(
            deps.calls,
            Arc::new(FakeBulkDispatchSignalRegistry::default()),
            deps.realtime,
            deps.clock,
        );

        let receipt = use_case
            .execute(EndCallCommand {
                id: call.id.to_string(),
                ended_by: caller_id,
            })
            .await
            .unwrap();

        assert_eq!(receipt.status, CallStatus::Ended);
        assert_eq!(receipt.ended_at, timestamp(1_700_000_040));
        assert_eq!(receipt.duration_seconds, Some(30));
        assert_eq!(
            *state.realtime.lock().unwrap(),
            [(
                callee_id,
                RealtimeEvent::CallEnded {
                    channel_id: "channel-1".to_string(),
                    ended_by: Some(caller_id),
                    reason: None,
                },
            )]
        );
    }

    #[tokio::test]
    async fn an_accepted_callee_can_end_the_call_and_notifies_the_caller() {
        let caller_id = UserId::generate();
        let callee_id = UserId::generate();
        let mut call = direct_call(caller_id, callee_id);
        call.accept(timestamp(1_700_000_010)).unwrap();
        let clock = Arc::new(TestClock::new(timestamp(1_700_000_040)));
        let (deps, state) = dependencies(clock);
        deps.calls.create(&call).await.unwrap();
        let use_case = EndCall::new(
            deps.calls,
            Arc::new(FakeBulkDispatchSignalRegistry::default()),
            deps.realtime,
            deps.clock,
        );

        let receipt = use_case
            .execute(EndCallCommand {
                id: call.channel_id.clone(),
                ended_by: callee_id,
            })
            .await
            .unwrap();

        assert_eq!(receipt.status, CallStatus::Ended);
        assert_eq!(receipt.duration_seconds, Some(30));
        assert_eq!(
            *state.realtime.lock().unwrap(),
            [(
                caller_id,
                RealtimeEvent::CallEnded {
                    channel_id: call.channel_id,
                    ended_by: Some(callee_id),
                    reason: None,
                },
            )]
        );
    }

    #[tokio::test]
    async fn ending_a_still_ringing_call_is_missed_not_ended() {
        let caller_id = UserId::generate();
        let first_callee = UserId::generate();
        let second_callee = UserId::generate();
        let first = fanout_call(caller_id, first_callee);
        let second = fanout_call(caller_id, second_callee);
        let clock = Arc::new(TestClock::new(timestamp(1_700_000_040)));
        let (deps, state) = dependencies(clock);
        deps.calls
            .create_batch(&[first.clone(), second])
            .await
            .unwrap();
        let use_case = EndCall::new(
            deps.calls.clone(),
            Arc::new(FakeBulkDispatchSignalRegistry::default()),
            deps.realtime,
            deps.clock,
        );

        let receipt = use_case
            .execute(EndCallCommand {
                id: first.channel_id.clone(),
                ended_by: caller_id,
            })
            .await
            .unwrap();

        assert_eq!(receipt.status, CallStatus::Missed);
        assert_eq!(receipt.ended_at, timestamp(1_700_000_040));
        assert_eq!(receipt.duration_seconds, None);
        assert!(deps
            .calls
            .find_by_channel_id(&first.channel_id)
            .await
            .unwrap()
            .iter()
            .all(|call| call.status == CallStatus::Missed));
        assert_eq!(
            *state.realtime.lock().unwrap(),
            [
                (
                    first_callee,
                    RealtimeEvent::CallEnded {
                        channel_id: first.channel_id.clone(),
                        ended_by: Some(caller_id),
                        reason: None,
                    },
                ),
                (
                    second_callee,
                    RealtimeEvent::CallEnded {
                        channel_id: first.channel_id,
                        ended_by: Some(caller_id),
                        reason: None,
                    },
                ),
            ]
        );
    }

    #[tokio::test]
    async fn a_non_participant_cannot_end_a_call() {
        let caller_id = UserId::generate();
        let callee_id = UserId::generate();
        let stranger = UserId::generate();
        let call = direct_call(caller_id, callee_id);
        let clock = Arc::new(TestClock::new(timestamp(1_700_000_040)));
        let (deps, state) = dependencies(clock);
        deps.calls.create(&call).await.unwrap();
        let use_case = EndCall::new(
            deps.calls.clone(),
            Arc::new(FakeBulkDispatchSignalRegistry::default()),
            deps.realtime,
            deps.clock,
        );

        let error = use_case
            .execute(EndCallCommand {
                id: call.channel_id.clone(),
                ended_by: stranger,
            })
            .await
            .unwrap_err();

        assert!(matches!(error, UseCaseError::NotACallParticipant));
        assert_eq!(
            deps.calls
                .find_by_channel_id(&call.channel_id)
                .await
                .unwrap()[0]
                .status,
            CallStatus::Ringing
        );
        assert!(state.realtime.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn ending_an_already_terminal_call_is_refused() {
        let caller_id = UserId::generate();
        let callee_id = UserId::generate();
        let original_ender = UserId::generate();
        let mut call = direct_call(caller_id, callee_id);
        call.accept(timestamp(1_700_000_010)).unwrap();
        call.end(original_ender, Some(30), timestamp(1_700_000_040))
            .unwrap();
        let clock = Arc::new(TestClock::new(timestamp(1_700_000_050)));
        let (deps, state) = dependencies(clock);
        deps.calls.create(&call).await.unwrap();
        let use_case = EndCall::new(
            deps.calls.clone(),
            Arc::new(FakeBulkDispatchSignalRegistry::default()),
            deps.realtime,
            deps.clock,
        );

        let error = use_case
            .execute(EndCallCommand {
                id: call.channel_id.clone(),
                ended_by: caller_id,
            })
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            UseCaseError::CallAlreadyTerminal {
                status: CallStatus::Ended
            }
        ));
        let stored = deps
            .calls
            .find_by_channel_id(&call.channel_id)
            .await
            .unwrap();
        assert_eq!(stored[0].ended_by, Some(original_ender));
        assert_eq!(stored[0].ended_at, Some(timestamp(1_700_000_040)));
        assert!(state.realtime.lock().unwrap().is_empty());
    }
}

//! [`AcceptCall`]: accept a ringing direct, store-fanout, or bulk call.

use std::sync::Arc;

use kudicall_common::{Clock, UserId};
use kudicall_domain::calls::port::{
    AcceptAttemptOutcome, BulkDispatchSignal, BulkDispatchSignalRegistry, CallRepository,
    SfuProvider,
};
use kudicall_domain::calls::DispatchKind;
use kudicall_domain::error::DomainError;
use kudicall_domain::realtime::RealtimePublisher;

use crate::error::UseCaseError;

/// A request to accept a call.
pub struct AcceptCallCommand {
    /// A channel id or call id.
    pub id: String,
    /// The callee accepting the call.
    pub accepting_user_id: UserId,
}

/// The room details produced by a successful accept.
#[derive(Debug, PartialEq, Eq)]
pub struct AcceptCallReceipt {
    /// The canonical channel id.
    pub channel_id: String,
    /// The accepting callee's room token.
    pub livekit_token: String,
    /// The SFU's public URL.
    pub server_url: String,
}

/// Coordinates call acceptance after the repository atomically chooses a winner.
pub struct AcceptCall {
    calls: Arc<dyn CallRepository>,
    signals: Arc<dyn BulkDispatchSignalRegistry>,
    sfu: Arc<dyn SfuProvider>,
    realtime: Arc<dyn RealtimePublisher>,
    clock: Arc<dyn Clock>,
}

impl AcceptCall {
    /// Build the use case.
    pub fn new(
        calls: Arc<dyn CallRepository>,
        signals: Arc<dyn BulkDispatchSignalRegistry>,
        sfu: Arc<dyn SfuProvider>,
        realtime: Arc<dyn RealtimePublisher>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            calls,
            signals,
            sfu,
            realtime,
            clock,
        }
    }

    /// Accept on behalf of the requested callee.
    ///
    /// # Transaction boundary
    ///
    /// The repository performs the direct/fan-out accept atomically. Realtime
    /// publication and SFU token minting happen only after that operation has
    /// returned a winning or idempotent-self outcome.
    ///
    /// # Errors
    ///
    /// Returns a structured use-case or domain error when the call cannot be
    /// accepted.
    pub async fn execute(&self, cmd: AcceptCallCommand) -> Result<AcceptCallReceipt, UseCaseError> {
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
                .is_some_and(|candidate| candidate.user_ids.contains(&cmd.accepting_user_id));
            if !is_current {
                return Err(UseCaseError::StaleDispatchAttempt);
            }
            self.signals
                .signal(
                    &channel_id,
                    BulkDispatchSignal::Accepted {
                        vendor_user_id: cmd.accepting_user_id,
                    },
                )
                .await?;
            return self.receipt(cmd.accepting_user_id, channel_id).await;
        }

        if !calls
            .iter()
            .any(|call| call.dispatch_callee() == Some(cmd.accepting_user_id))
        {
            return Err(UseCaseError::NotACallParticipant);
        }

        let outcome = self
            .calls
            .try_accept(&channel_id, cmd.accepting_user_id, self.clock.now())
            .await?;
        let call = match outcome {
            AcceptAttemptOutcome::Won { call }
            | AcceptAttemptOutcome::AlreadyAcceptedBySelf { call } => call,
            AcceptAttemptOutcome::LostRace { accepted_by } => {
                return Err(UseCaseError::AcceptRaceLost { accepted_by });
            }
            AcceptAttemptOutcome::Terminal { call } => {
                return Err(UseCaseError::CallAlreadyTerminal {
                    status: call.status,
                });
            }
            AcceptAttemptOutcome::NotFound => return Err(DomainError::CallNotFound.into()),
        };

        if let Err(error) = self
            .realtime
            .publish(
                call.caller_id,
                kudicall_domain::realtime::RealtimeEvent::CallAccepted {
                    call_id: call.id,
                    channel_id: channel_id.clone(),
                    accepted_by: cmd.accepting_user_id,
                },
            )
            .await
        {
            tracing::warn!(%error, "failed to publish call-accepted event");
        }
        for losing_callee in calls
            .iter()
            .filter_map(|call| call.dispatch_callee())
            .filter(|callee| *callee != cmd.accepting_user_id)
        {
            if let Err(error) = self
                .realtime
                .publish(
                    losing_callee,
                    kudicall_domain::realtime::RealtimeEvent::CallEnded {
                        channel_id: channel_id.clone(),
                        ended_by: Some(cmd.accepting_user_id),
                        reason: Some("answered_elsewhere".to_string()),
                    },
                )
                .await
            {
                tracing::warn!(%error, "failed to dismiss losing call recipient");
            }
        }

        self.receipt(cmd.accepting_user_id, channel_id).await
    }

    async fn receipt(
        &self,
        accepting_user_id: UserId,
        channel_id: String,
    ) -> Result<AcceptCallReceipt, UseCaseError> {
        let livekit_token = self
            .sfu
            .mint_room_token(&accepting_user_id.to_string(), &channel_id)
            .await?;
        Ok(AcceptCallReceipt {
            channel_id,
            livekit_token,
            server_url: self.sfu.server_url(),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::{TimeZone, Utc};
    use kudicall_common::{CallId, Clock, StoreId, TestClock, UserId};
    use kudicall_domain::calls::port::{BulkDispatchSignal, BulkDispatchSignalRegistry};
    use kudicall_domain::calls::{
        BulkDispatchCandidate, BulkDispatchState, BulkTarget, Call, CallStatus, CallType,
        DispatchKind,
    };
    use kudicall_domain::realtime::RealtimeEvent;

    use super::{AcceptCall, AcceptCallCommand};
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

    #[tokio::test]
    async fn a_direct_accept_wins_and_mints_a_token() {
        let caller_id = UserId::generate();
        let callee_id = UserId::generate();
        let call = direct_call(caller_id, callee_id);
        let (deps, state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let use_case = AcceptCall::new(
            deps.calls,
            Arc::new(FakeBulkDispatchSignalRegistry::default()),
            deps.sfu,
            deps.realtime,
            deps.clock,
        );

        let receipt = use_case
            .execute(AcceptCallCommand {
                id: call.id.to_string(),
                accepting_user_id: callee_id,
            })
            .await
            .unwrap();

        assert_eq!(receipt.channel_id, call.channel_id);
        assert_eq!(state.calls.lock().unwrap()[0].status, CallStatus::Accepted);
        assert_eq!(state.sfu_token_mints.lock().unwrap().len(), 1);
        assert!(state.realtime.lock().unwrap().iter().any(|(recipient, event)| {
            *recipient == caller_id
                && matches!(event, RealtimeEvent::CallAccepted { accepted_by, .. } if *accepted_by == callee_id)
        }));
    }

    #[tokio::test]
    async fn a_fan_out_accept_dismisses_the_losing_siblings_with_answered_elsewhere() {
        let caller_id = UserId::generate();
        let winner = UserId::generate();
        let loser = UserId::generate();
        let calls = [
            fanout_call(caller_id, winner),
            fanout_call(caller_id, loser),
        ];
        let (deps, state) = dependencies(clock());
        deps.calls.create_batch(&calls).await.unwrap();
        let use_case = AcceptCall::new(
            deps.calls,
            Arc::new(FakeBulkDispatchSignalRegistry::default()),
            deps.sfu,
            deps.realtime,
            deps.clock,
        );

        use_case
            .execute(AcceptCallCommand {
                id: "channel-1".to_string(),
                accepting_user_id: winner,
            })
            .await
            .unwrap();

        assert!(state
            .realtime
            .lock()
            .unwrap()
            .iter()
            .any(|(recipient, event)| {
                *recipient == loser
                    && matches!(
                        event,
                        RealtimeEvent::CallEnded {
                            ended_by: Some(ended_by),
                            reason: Some(reason),
                            ..
                        } if *ended_by == winner && reason == "answered_elsewhere"
                    )
            }));
    }

    #[tokio::test]
    async fn a_second_accept_after_a_winner_returns_accept_race_lost() {
        let winner = UserId::generate();
        let loser = UserId::generate();
        let caller_id = UserId::generate();
        let calls = [
            fanout_call(caller_id, winner),
            fanout_call(caller_id, loser),
        ];
        let (deps, state) = dependencies(clock());
        deps.calls.create_batch(&calls).await.unwrap();
        let use_case = AcceptCall::new(
            deps.calls,
            Arc::new(FakeBulkDispatchSignalRegistry::default()),
            deps.sfu,
            deps.realtime,
            deps.clock,
        );
        use_case
            .execute(AcceptCallCommand {
                id: "channel-1".to_string(),
                accepting_user_id: winner,
            })
            .await
            .unwrap();

        let error = use_case
            .execute(AcceptCallCommand {
                id: "channel-1".to_string(),
                accepting_user_id: loser,
            })
            .await
            .unwrap_err();

        assert!(
            matches!(error, UseCaseError::AcceptRaceLost { accepted_by } if accepted_by == winner)
        );
        assert_eq!(state.sfu_token_mints.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn repeating_your_own_accept_is_idempotent_and_mints_a_fresh_token() {
        let caller_id = UserId::generate();
        let callee_id = UserId::generate();
        let call = direct_call(caller_id, callee_id);
        let (deps, state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let use_case = AcceptCall::new(
            deps.calls,
            Arc::new(FakeBulkDispatchSignalRegistry::default()),
            deps.sfu,
            deps.realtime,
            deps.clock,
        );
        use_case
            .execute(AcceptCallCommand {
                id: call.channel_id.clone(),
                accepting_user_id: callee_id,
            })
            .await
            .unwrap();

        let receipt = use_case
            .execute(AcceptCallCommand {
                id: call.channel_id.clone(),
                accepting_user_id: callee_id,
            })
            .await
            .unwrap();

        assert_eq!(receipt.channel_id, call.channel_id);
        assert_eq!(state.sfu_token_mints.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn accepting_an_unknown_id_returns_call_not_found_without_minting() {
        let (deps, state) = dependencies(clock());
        let use_case = AcceptCall::new(
            deps.calls,
            Arc::new(FakeBulkDispatchSignalRegistry::default()),
            deps.sfu,
            deps.realtime,
            deps.clock,
        );

        let error = use_case
            .execute(AcceptCallCommand {
                id: "missing".to_string(),
                accepting_user_id: UserId::generate(),
            })
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            UseCaseError::Domain(kudicall_domain::error::DomainError::CallNotFound)
        ));
        assert!(state.sfu_token_mints.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn accepting_an_already_declined_call_returns_call_already_terminal() {
        let callee_id = UserId::generate();
        let mut call = direct_call(UserId::generate(), callee_id);
        call.decline(None, None, clock().now()).unwrap();
        let (deps, state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let use_case = AcceptCall::new(
            deps.calls,
            Arc::new(FakeBulkDispatchSignalRegistry::default()),
            deps.sfu,
            deps.realtime,
            deps.clock,
        );

        let error = use_case
            .execute(AcceptCallCommand {
                id: call.channel_id,
                accepting_user_id: callee_id,
            })
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            UseCaseError::CallAlreadyTerminal {
                status: CallStatus::Declined
            }
        ));
        assert!(state.sfu_token_mints.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_bulk_accept_from_the_current_candidate_signals_the_registry() {
        let candidate_id = UserId::generate();
        let call = bulk_call(UserId::generate(), candidate_id);
        let (deps, state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let signals = Arc::new(FakeBulkDispatchSignalRegistry::default());
        signals.register(&call.channel_id).await.unwrap();
        let use_case = AcceptCall::new(
            deps.calls,
            signals.clone(),
            deps.sfu,
            deps.realtime,
            deps.clock,
        );

        use_case
            .execute(AcceptCallCommand {
                id: call.channel_id.clone(),
                accepting_user_id: candidate_id,
            })
            .await
            .unwrap();

        assert_eq!(
            signals.recorded_signals(),
            [(
                call.channel_id,
                BulkDispatchSignal::Accepted {
                    vendor_user_id: candidate_id,
                },
            )]
        );
        assert_eq!(state.sfu_token_mints.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_bulk_accept_from_a_stale_candidate_is_refused() {
        let call = bulk_call(UserId::generate(), UserId::generate());
        let stale_id = UserId::generate();
        let (deps, state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let signals = Arc::new(FakeBulkDispatchSignalRegistry::default());
        signals.register(&call.channel_id).await.unwrap();
        let use_case = AcceptCall::new(
            deps.calls,
            signals.clone(),
            deps.sfu,
            deps.realtime,
            deps.clock,
        );

        let error = use_case
            .execute(AcceptCallCommand {
                id: call.channel_id,
                accepting_user_id: stale_id,
            })
            .await
            .unwrap_err();

        assert!(matches!(error, UseCaseError::StaleDispatchAttempt));
        assert!(signals.recorded_signals().is_empty());
        assert!(state.sfu_token_mints.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_non_participant_cannot_accept() {
        let call = direct_call(UserId::generate(), UserId::generate());
        let (deps, state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let use_case = AcceptCall::new(
            deps.calls,
            Arc::new(FakeBulkDispatchSignalRegistry::default()),
            deps.sfu,
            deps.realtime,
            deps.clock,
        );

        let error = use_case
            .execute(AcceptCallCommand {
                id: call.channel_id,
                accepting_user_id: UserId::generate(),
            })
            .await
            .unwrap_err();

        assert!(matches!(error, UseCaseError::NotACallParticipant));
        assert!(state.sfu_token_mints.lock().unwrap().is_empty());
    }
}

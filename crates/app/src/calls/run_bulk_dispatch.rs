//! [`RunBulkDispatch`]: ring a bulk call's candidates one store at a time.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use kudicall_common::{CallId, Clock};
use kudicall_domain::calls::port::{
    AcceptAttemptOutcome, BulkDispatchSignal, BulkDispatchSignalRegistry, CallRepository,
    SfuProvider,
};
use kudicall_domain::calls::{
    BulkDispatchOutcome, BulkDispatchState, DispatchKind, TerminalReason,
};
use kudicall_domain::error::DomainError;
use kudicall_domain::notification::{DeviceTokenRepository, PushPayload, PushSender};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};

use crate::error::UseCaseError;

/// Inputs for one complete bulk-dispatch run.
pub struct RunBulkDispatchCommand {
    /// The bulk call to dispatch.
    pub call_id: CallId,
    /// How long to wait for each candidate's response.
    pub vendor_timeout: Duration,
}

/// How a bulk-dispatch run concluded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunBulkDispatchOutcome {
    /// A candidate accepted the call.
    Accepted,
    /// The queue had no candidate left to ring.
    Exhausted {
        /// Why no candidate accepted.
        reason: TerminalReason,
    },
    /// The caller cancelled while a candidate was ringing.
    CallerHungUp,
}

/// Runs a bulk call's candidate queue to completion.
pub struct RunBulkDispatch {
    calls: Arc<dyn CallRepository>,
    signals: Arc<dyn BulkDispatchSignalRegistry>,
    sfu: Arc<dyn SfuProvider>,
    push: Arc<dyn PushSender>,
    device_tokens: Arc<dyn DeviceTokenRepository>,
    realtime: Arc<dyn RealtimePublisher>,
    clock: Arc<dyn Clock>,
}

struct SignalRegistration {
    signals: Arc<dyn BulkDispatchSignalRegistry>,
    channel_id: String,
}

impl Drop for SignalRegistration {
    fn drop(&mut self) {
        if let Err(error) = self.signals.unregister(&self.channel_id) {
            tracing::warn!(%error, channel_id = %self.channel_id, "failed to unregister bulk-dispatch signal channel");
        }
    }
}

impl RunBulkDispatch {
    /// Build the bulk-dispatch use case.
    // The use case coordinates the dispatch persistence, live signal, and
    // delivery ports; grouping them would only hide that construction work.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        calls: Arc<dyn CallRepository>,
        signals: Arc<dyn BulkDispatchSignalRegistry>,
        sfu: Arc<dyn SfuProvider>,
        push: Arc<dyn PushSender>,
        device_tokens: Arc<dyn DeviceTokenRepository>,
        realtime: Arc<dyn RealtimePublisher>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            calls,
            signals,
            sfu,
            push,
            device_tokens,
            realtime,
            clock,
        }
    }

    /// Register the dispatch and resolve an empty candidate queue.
    pub async fn execute(
        &self,
        cmd: RunBulkDispatchCommand,
    ) -> Result<RunBulkDispatchOutcome, UseCaseError> {
        let call = self
            .calls
            .find_by_id(cmd.call_id)
            .await?
            .ok_or(DomainError::CallNotFound)?;
        let DispatchKind::Bulk { state, .. } = call.dispatch.clone() else {
            return Err(DomainError::Storage(
                "RunBulkDispatch called on a non-bulk call".to_string(),
            )
            .into());
        };

        self.signals.register(&call.channel_id).await?;
        let _registration = SignalRegistration {
            signals: self.signals.clone(),
            channel_id: call.channel_id.clone(),
        };
        self.run(&call, state, cmd.vendor_timeout).await
    }

    async fn run(
        &self,
        call: &kudicall_domain::calls::Call,
        mut state: BulkDispatchState,
        vendor_timeout: Duration,
    ) -> Result<RunBulkDispatchOutcome, UseCaseError> {
        if state.queue.is_empty() {
            self.calls
                .terminate_channel(&call.channel_id, call.caller_id, self.clock.now())
                .await?;
            self.notify_caller_ended(call, TerminalReason::NoVendorsAvailable)
                .await;
            return Ok(RunBulkDispatchOutcome::Exhausted {
                reason: TerminalReason::NoVendorsAvailable,
            });
        }

        loop {
            if state.is_exhausted() {
                let reason = Self::failure_reason(&state);
                self.calls
                    .terminate_channel(&call.channel_id, call.caller_id, self.clock.now())
                    .await?;
                self.notify_caller_ended(call, reason).await;
                return Ok(RunBulkDispatchOutcome::Exhausted { reason });
            }

            state.mark_current_ringing(self.clock.now());
            // Fallback authorization needs the current ring window before delivery.
            self.calls.save_bulk_dispatch_state(call.id, &state).await?;
            self.ring_current(call, &state).await;
            loop {
                match self.signals.wait(&call.channel_id, vendor_timeout).await? {
                    None => {
                        state.record_outcome(BulkDispatchOutcome::TimedOut, self.clock.now());
                        self.calls.save_bulk_dispatch_state(call.id, &state).await?;
                        break;
                    }
                    Some(BulkDispatchSignal::Reviewing) => continue,
                    Some(BulkDispatchSignal::Declined) => {
                        state.record_outcome(BulkDispatchOutcome::Declined, self.clock.now());
                        self.calls.save_bulk_dispatch_state(call.id, &state).await?;
                        break;
                    }
                    Some(BulkDispatchSignal::Accepted { vendor_user_id }) => {
                        let is_current_candidate = state
                            .current()
                            .is_some_and(|candidate| candidate.user_ids.contains(&vendor_user_id));
                        if !is_current_candidate {
                            continue;
                        }
                        match self
                            .calls
                            .try_accept(&call.channel_id, vendor_user_id, self.clock.now())
                            .await?
                        {
                            AcceptAttemptOutcome::Won { .. }
                            | AcceptAttemptOutcome::AlreadyAcceptedBySelf { .. } => {}
                            AcceptAttemptOutcome::LostRace { accepted_by } => {
                                return Err(UseCaseError::AcceptRaceLost { accepted_by });
                            }
                            AcceptAttemptOutcome::Terminal { call } => {
                                return Err(UseCaseError::CallAlreadyTerminal {
                                    status: call.status,
                                });
                            }
                            AcceptAttemptOutcome::NotFound => {
                                return Err(UseCaseError::StaleDispatchAttempt);
                            }
                        }
                        state.record_outcome(BulkDispatchOutcome::Accepted, self.clock.now());
                        self.calls.save_bulk_dispatch_state(call.id, &state).await?;
                        self.notify_caller_connected(call, vendor_user_id).await;
                        return Ok(RunBulkDispatchOutcome::Accepted);
                    }
                    Some(BulkDispatchSignal::CallerHungUp) => {
                        self.notify_current_candidate_ended(
                            call,
                            &state,
                            Some(call.caller_id),
                            Some("cancelled"),
                        )
                        .await;
                        state.record_outcome(BulkDispatchOutcome::Cancelled, self.clock.now());
                        self.calls.save_bulk_dispatch_state(call.id, &state).await?;
                        self.calls
                            .terminate_channel(&call.channel_id, call.caller_id, self.clock.now())
                            .await?;
                        return Ok(RunBulkDispatchOutcome::CallerHungUp);
                    }
                }
            }
        }
    }

    fn failure_reason(state: &BulkDispatchState) -> TerminalReason {
        let has_declined = state
            .queue
            .iter()
            .any(|candidate| candidate.outcome == Some(BulkDispatchOutcome::Declined));
        let has_timed_out = state
            .queue
            .iter()
            .any(|candidate| candidate.outcome == Some(BulkDispatchOutcome::TimedOut));
        match (has_declined, has_timed_out) {
            (true, false) => TerminalReason::AllDeclined,
            (false, true) => TerminalReason::AllTimedOut,
            (true, true) => TerminalReason::Mixed,
            (false, false) => TerminalReason::NoVendorsAvailable,
        }
    }

    async fn ring_current(&self, call: &kudicall_domain::calls::Call, state: &BulkDispatchState) {
        let Some(candidate) = state.current() else {
            return;
        };

        for user_id in &candidate.user_ids {
            if let Err(error) = self
                .realtime
                .publish(
                    *user_id,
                    RealtimeEvent::IncomingCall {
                        call_id: call.id,
                        channel_id: call.channel_id.clone(),
                        caller_id: call.caller_id,
                        call_type: call.call_type,
                    },
                )
                .await
            {
                tracing::warn!(%error, "failed to publish bulk-dispatch incoming call");
            }

            let tokens = match self.device_tokens.list_for_user(*user_id).await {
                Ok(tokens) => tokens,
                Err(error) => {
                    tracing::warn!(%error, "failed to list bulk-dispatch device tokens");
                    continue;
                }
            };
            let mut data = BTreeMap::new();
            data.insert("channel_id".to_string(), call.channel_id.clone());
            data.insert("caller_id".to_string(), call.caller_id.to_string());
            data.insert("store_id".to_string(), candidate.store_id.to_string());
            match self
                .sfu
                .mint_room_token(&user_id.to_string(), &call.channel_id)
                .await
            {
                Ok(token) => {
                    data.insert("livekit_token".to_string(), token);
                }
                Err(error) => {
                    tracing::warn!(%error, "failed to mint bulk-dispatch room token");
                }
            }
            let payload = PushPayload {
                title: "Incoming call".to_string(),
                body: "A customer wants to speak with you".to_string(),
                data,
            };
            for token in tokens {
                if let Err(error) = self.push.send(&token, &payload).await {
                    tracing::warn!(%error, "failed to send bulk-dispatch push notification");
                }
            }
        }
    }

    async fn notify_caller_connected(
        &self,
        call: &kudicall_domain::calls::Call,
        vendor_user_id: kudicall_common::UserId,
    ) {
        if let Err(error) = self
            .realtime
            .publish(
                call.caller_id,
                RealtimeEvent::CallAccepted {
                    call_id: call.id,
                    channel_id: call.channel_id.clone(),
                    accepted_by: vendor_user_id,
                },
            )
            .await
        {
            tracing::warn!(%error, "failed to publish bulk-dispatch call accepted");
        }
    }

    async fn notify_current_candidate_ended(
        &self,
        call: &kudicall_domain::calls::Call,
        state: &BulkDispatchState,
        ended_by: Option<kudicall_common::UserId>,
        reason: Option<&str>,
    ) {
        let Some(candidate) = state.current() else {
            return;
        };
        for user_id in &candidate.user_ids {
            if let Err(error) = self
                .realtime
                .publish(
                    *user_id,
                    RealtimeEvent::CallEnded {
                        channel_id: call.channel_id.clone(),
                        ended_by,
                        reason: reason.map(str::to_string),
                    },
                )
                .await
            {
                tracing::warn!(%error, "failed to publish bulk-dispatch call ended");
            }
        }
    }

    async fn notify_caller_ended(
        &self,
        call: &kudicall_domain::calls::Call,
        reason: TerminalReason,
    ) {
        if let Err(error) = self
            .realtime
            .publish(
                call.caller_id,
                RealtimeEvent::CallEnded {
                    channel_id: call.channel_id.clone(),
                    ended_by: None,
                    reason: Some(reason.as_str().to_string()),
                },
            )
            .await
        {
            tracing::warn!(%error, "failed to publish bulk-dispatch exhaustion");
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use chrono::{TimeZone, Utc};
    use kudicall_common::{CallId, StoreId, TestClock, UserId};
    use kudicall_domain::calls::port::{BulkDispatchSignal, BulkDispatchSignalRegistry};
    use kudicall_domain::calls::{
        BulkDispatchCandidate, BulkDispatchOutcome, BulkDispatchState, BulkTarget, Call, CallType,
        DispatchKind, TerminalReason,
    };
    use kudicall_domain::error::DomainError;
    use kudicall_domain::realtime::RealtimeEvent;

    use super::{RunBulkDispatch, RunBulkDispatchCommand, RunBulkDispatchOutcome};
    use crate::calls::testing::{dependencies, FakeBulkDispatchSignalRegistry};

    #[derive(Default)]
    struct BlockingSignalRegistry {
        registered: AtomicBool,
    }

    #[async_trait::async_trait]
    impl BulkDispatchSignalRegistry for BlockingSignalRegistry {
        async fn register(&self, _channel_id: &str) -> Result<(), DomainError> {
            self.registered.store(true, Ordering::SeqCst);
            Ok(())
        }

        fn unregister(&self, _channel_id: &str) -> Result<(), DomainError> {
            self.registered.store(false, Ordering::SeqCst);
            Ok(())
        }

        async fn signal(
            &self,
            _channel_id: &str,
            _signal: BulkDispatchSignal,
        ) -> Result<(), DomainError> {
            Ok(())
        }

        async fn wait(
            &self,
            _channel_id: &str,
            _timeout: Duration,
        ) -> Result<Option<BulkDispatchSignal>, DomainError> {
            std::future::pending().await
        }
    }

    fn clock() -> Arc<TestClock> {
        Arc::new(TestClock::new(
            Utc.timestamp_opt(1_700_000_000, 0)
                .single()
                .expect("fixed timestamp must be valid"),
        ))
    }

    fn candidate(user_id: UserId) -> BulkDispatchCandidate {
        BulkDispatchCandidate {
            store_id: StoreId::generate(),
            user_ids: vec![user_id],
            relevance_score: rust_decimal::Decimal::new(90, 2),
            outcome: None,
            ring_started_at: None,
            ring_ended_at: None,
        }
    }

    fn bulk_call(caller_id: UserId, queue: Vec<BulkDispatchCandidate>) -> Call {
        Call::new(
            CallId::generate(),
            caller_id,
            DispatchKind::Bulk {
                target: BulkTarget::Category(41),
                state: BulkDispatchState {
                    queue,
                    current_attempt_index: 0,
                },
            },
            CallType::Audio,
            "channel-1".to_string(),
            Utc.timestamp_opt(1_700_000_000, 0)
                .single()
                .expect("fixed timestamp must be valid"),
        )
    }

    #[tokio::test]
    async fn an_empty_queue_is_immediately_no_vendors_available() {
        let caller_id = UserId::generate();
        let call = bulk_call(caller_id, Vec::new());
        let (deps, state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let use_case = RunBulkDispatch::new(
            deps.calls,
            Arc::new(FakeBulkDispatchSignalRegistry::default()),
            deps.sfu,
            deps.push,
            deps.device_tokens,
            deps.realtime,
            deps.clock,
        );

        let outcome = use_case
            .execute(RunBulkDispatchCommand {
                call_id: call.id,
                vendor_timeout: Duration::from_millis(1),
            })
            .await
            .unwrap();

        assert_eq!(
            outcome,
            RunBulkDispatchOutcome::Exhausted {
                reason: TerminalReason::NoVendorsAvailable,
            }
        );
        assert!(state
            .realtime
            .lock()
            .unwrap()
            .iter()
            .any(|(recipient, event)| {
                *recipient == caller_id
                    && matches!(
                        event,
                        RealtimeEvent::CallEnded {
                            channel_id,
                            ended_by: None,
                            reason: Some(reason),
                        } if *channel_id == call.channel_id && reason == "no_vendors_available"
                    )
            }));
    }

    #[tokio::test]
    async fn every_candidate_timing_out_exhausts_the_queue_with_all_timed_out() {
        let caller_id = UserId::generate();
        let call = bulk_call(
            caller_id,
            vec![candidate(UserId::generate()), candidate(UserId::generate())],
        );
        let (deps, state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let signals = Arc::new(FakeBulkDispatchSignalRegistry::default());
        signals.queue_wait_results(&call.channel_id, [None, None]);
        let use_case = RunBulkDispatch::new(
            deps.calls,
            signals.clone(),
            deps.sfu,
            deps.push,
            deps.device_tokens,
            deps.realtime,
            deps.clock,
        );

        let outcome = use_case
            .execute(RunBulkDispatchCommand {
                call_id: call.id,
                vendor_timeout: Duration::from_millis(1),
            })
            .await
            .unwrap();

        assert_eq!(
            outcome,
            RunBulkDispatchOutcome::Exhausted {
                reason: TerminalReason::AllTimedOut,
            }
        );
        let stored = state.calls.lock().unwrap();
        let DispatchKind::Bulk {
            state: dispatch, ..
        } = &stored[0].dispatch
        else {
            panic!("expected bulk call");
        };
        assert_eq!(dispatch.current_attempt_index, 2);
        assert!(dispatch
            .queue
            .iter()
            .all(|candidate| candidate.outcome == Some(BulkDispatchOutcome::TimedOut)));
        assert_eq!(state.bulk_dispatch_state_saves.lock().unwrap().len(), 4);
    }

    #[tokio::test]
    async fn a_decline_advances_to_the_next_candidate() {
        let caller_id = UserId::generate();
        let first_vendor = UserId::generate();
        let second_vendor = UserId::generate();
        let call = bulk_call(
            caller_id,
            vec![candidate(first_vendor), candidate(second_vendor)],
        );
        let (deps, state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let signals = Arc::new(FakeBulkDispatchSignalRegistry::default());
        signals.queue_wait_results(&call.channel_id, [Some(BulkDispatchSignal::Declined), None]);
        let use_case = RunBulkDispatch::new(
            deps.calls,
            signals.clone(),
            deps.sfu,
            deps.push,
            deps.device_tokens,
            deps.realtime,
            deps.clock,
        );

        let outcome = use_case
            .execute(RunBulkDispatchCommand {
                call_id: call.id,
                vendor_timeout: Duration::from_millis(1),
            })
            .await
            .unwrap();

        assert_eq!(
            outcome,
            RunBulkDispatchOutcome::Exhausted {
                reason: TerminalReason::Mixed,
            }
        );
        let stored = state.calls.lock().unwrap();
        let DispatchKind::Bulk {
            state: dispatch, ..
        } = &stored[0].dispatch
        else {
            panic!("expected bulk call");
        };
        assert_eq!(dispatch.current_attempt_index, 2);
        assert_eq!(
            dispatch.queue[0].outcome,
            Some(BulkDispatchOutcome::Declined)
        );
        assert_eq!(
            dispatch.queue[1].outcome,
            Some(BulkDispatchOutcome::TimedOut)
        );
    }

    #[tokio::test]
    async fn a_reviewing_signal_does_not_advance_the_cursor() {
        let caller_id = UserId::generate();
        let vendor_id = UserId::generate();
        let call = bulk_call(caller_id, vec![candidate(vendor_id)]);
        let (deps, state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let signals = Arc::new(FakeBulkDispatchSignalRegistry::default());
        signals.queue_wait_results(
            &call.channel_id,
            [
                Some(BulkDispatchSignal::Reviewing),
                Some(BulkDispatchSignal::Declined),
            ],
        );
        let use_case = RunBulkDispatch::new(
            deps.calls,
            signals,
            deps.sfu,
            deps.push,
            deps.device_tokens,
            deps.realtime,
            deps.clock,
        );

        let outcome = use_case
            .execute(RunBulkDispatchCommand {
                call_id: call.id,
                vendor_timeout: Duration::from_millis(1),
            })
            .await
            .unwrap();

        assert_eq!(
            outcome,
            RunBulkDispatchOutcome::Exhausted {
                reason: TerminalReason::AllDeclined,
            }
        );
        assert_eq!(state.bulk_dispatch_state_saves.lock().unwrap().len(), 2);
        let events = state.realtime.lock().unwrap();
        assert_eq!(
            events
                .iter()
                .filter(|(_, event)| matches!(event, RealtimeEvent::IncomingCall { .. }))
                .count(),
            1
        );
    }

    #[tokio::test]
    async fn an_accept_settles_the_call_and_publishes_call_accepted_to_the_caller() {
        let caller_id = UserId::generate();
        let vendor_id = UserId::generate();
        let call = bulk_call(caller_id, vec![candidate(vendor_id)]);
        let (deps, state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let signals = Arc::new(FakeBulkDispatchSignalRegistry::default());
        signals.queue_wait_results(
            &call.channel_id,
            [Some(BulkDispatchSignal::Accepted {
                vendor_user_id: vendor_id,
            })],
        );
        let use_case = RunBulkDispatch::new(
            deps.calls,
            signals.clone(),
            deps.sfu,
            deps.push,
            deps.device_tokens,
            deps.realtime,
            deps.clock,
        );

        let outcome = use_case
            .execute(RunBulkDispatchCommand {
                call_id: call.id,
                vendor_timeout: Duration::from_millis(1),
            })
            .await
            .unwrap();

        assert_eq!(outcome, RunBulkDispatchOutcome::Accepted);
        assert_eq!(state.bulk_dispatch_state_saves.lock().unwrap().len(), 2);
        assert!(state.realtime.lock().unwrap().iter().any(|(recipient, event)| {
            *recipient == caller_id
                && matches!(
                    event,
                    RealtimeEvent::CallAccepted {
                        call_id,
                        channel_id,
                        accepted_by,
                    } if *call_id == call.id && channel_id == &call.channel_id && *accepted_by == vendor_id
                )
        }));
        signals
            .signal(&call.channel_id, BulkDispatchSignal::Declined)
            .await
            .unwrap();
        signals.register(&call.channel_id).await.unwrap();
        assert_eq!(
            signals
                .wait(&call.channel_id, Duration::from_millis(1))
                .await
                .unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn an_out_of_turn_accept_is_ignored_until_its_candidate_is_current() {
        let caller_id = UserId::generate();
        let first_vendor = UserId::generate();
        let second_vendor = UserId::generate();
        let call = bulk_call(
            caller_id,
            vec![candidate(first_vendor), candidate(second_vendor)],
        );
        let (deps, state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let signals = Arc::new(FakeBulkDispatchSignalRegistry::default());
        signals.queue_wait_results(
            &call.channel_id,
            [
                Some(BulkDispatchSignal::Accepted {
                    vendor_user_id: second_vendor,
                }),
                Some(BulkDispatchSignal::Declined),
                None,
            ],
        );
        let use_case = RunBulkDispatch::new(
            deps.calls,
            signals,
            deps.sfu,
            deps.push,
            deps.device_tokens,
            deps.realtime,
            deps.clock,
        );

        let outcome = use_case
            .execute(RunBulkDispatchCommand {
                call_id: call.id,
                vendor_timeout: Duration::from_millis(1),
            })
            .await
            .unwrap();

        assert_eq!(
            outcome,
            RunBulkDispatchOutcome::Exhausted {
                reason: TerminalReason::Mixed,
            }
        );
        let snapshots = state.bulk_dispatch_state_saves.lock().unwrap();
        assert_eq!(snapshots.len(), 4);
        assert!(snapshots[0].1.queue[0].ring_started_at.is_some());
        assert!(snapshots[2].1.queue[1].ring_started_at.is_some());
        assert_eq!(
            snapshots[1].1.queue[0].outcome,
            Some(BulkDispatchOutcome::Declined)
        );
        assert_eq!(
            snapshots[3].1.queue[1].outcome,
            Some(BulkDispatchOutcome::TimedOut)
        );
    }

    #[tokio::test]
    async fn dropping_dispatch_mid_wait_unregisters_its_signal_channel() {
        let call = bulk_call(UserId::generate(), vec![candidate(UserId::generate())]);
        let (deps, _state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let signals = Arc::new(BlockingSignalRegistry::default());
        let use_case = RunBulkDispatch::new(
            deps.calls,
            signals.clone(),
            deps.sfu,
            deps.push,
            deps.device_tokens,
            deps.realtime,
            deps.clock,
        );

        let dispatch = tokio::spawn(async move {
            use_case
                .execute(RunBulkDispatchCommand {
                    call_id: call.id,
                    vendor_timeout: Duration::from_secs(60),
                })
                .await
        });
        while !signals.registered.load(Ordering::SeqCst) {
            tokio::task::yield_now().await;
        }
        dispatch.abort();
        let join_error = dispatch.await.unwrap_err();

        assert!(join_error.is_cancelled());
        assert!(!signals.registered.load(Ordering::SeqCst));
    }

    #[tokio::test]
    async fn a_caller_hangup_mid_queue_stops_the_loop_and_publishes_call_ended() {
        let caller_id = UserId::generate();
        let first_vendor = UserId::generate();
        let call = bulk_call(
            caller_id,
            vec![candidate(first_vendor), candidate(UserId::generate())],
        );
        let (deps, state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let signals = Arc::new(FakeBulkDispatchSignalRegistry::default());
        signals.queue_wait_results(&call.channel_id, [Some(BulkDispatchSignal::CallerHungUp)]);
        let use_case = RunBulkDispatch::new(
            deps.calls,
            signals,
            deps.sfu,
            deps.push,
            deps.device_tokens,
            deps.realtime,
            deps.clock,
        );

        let outcome = use_case
            .execute(RunBulkDispatchCommand {
                call_id: call.id,
                vendor_timeout: Duration::from_millis(1),
            })
            .await
            .unwrap();

        assert_eq!(outcome, RunBulkDispatchOutcome::CallerHungUp);
        let stored = state.calls.lock().unwrap();
        assert_eq!(stored[0].status, kudicall_domain::calls::CallStatus::Missed);
        drop(stored);
        assert_eq!(state.bulk_dispatch_state_saves.lock().unwrap().len(), 2);
        assert!(state.realtime.lock().unwrap().iter().any(|(recipient, event)| {
            *recipient == first_vendor
                && matches!(
                    event,
                    RealtimeEvent::CallEnded {
                        channel_id,
                        ended_by: Some(ended_by),
                        reason: Some(reason),
                    } if channel_id == &call.channel_id && *ended_by == caller_id && reason == "cancelled"
                )
        }));
    }

    #[tokio::test]
    async fn a_mix_of_declines_and_timeouts_reports_mixed() {
        let caller_id = UserId::generate();
        let call = bulk_call(
            caller_id,
            vec![candidate(UserId::generate()), candidate(UserId::generate())],
        );
        let (deps, state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let signals = Arc::new(FakeBulkDispatchSignalRegistry::default());
        signals.queue_wait_results(&call.channel_id, [Some(BulkDispatchSignal::Declined), None]);
        let use_case = RunBulkDispatch::new(
            deps.calls,
            signals,
            deps.sfu,
            deps.push,
            deps.device_tokens,
            deps.realtime,
            deps.clock,
        );

        let outcome = use_case
            .execute(RunBulkDispatchCommand {
                call_id: call.id,
                vendor_timeout: Duration::from_millis(1),
            })
            .await
            .unwrap();

        assert_eq!(
            outcome,
            RunBulkDispatchOutcome::Exhausted {
                reason: TerminalReason::Mixed,
            }
        );
        assert!(state
            .realtime
            .lock()
            .unwrap()
            .iter()
            .any(|(recipient, event)| {
                *recipient == caller_id
                    && matches!(
                        event,
                        RealtimeEvent::CallEnded {
                            ended_by: None,
                            reason: Some(reason),
                            ..
                        } if reason == "mixed"
                    )
            }));
    }

    #[tokio::test]
    async fn each_settled_attempt_is_persisted_immediately_not_batched_at_the_end() {
        let caller_id = UserId::generate();
        let call = bulk_call(
            caller_id,
            vec![candidate(UserId::generate()), candidate(UserId::generate())],
        );
        let (deps, state) = dependencies(clock());
        deps.calls.create(&call).await.unwrap();
        let signals = Arc::new(FakeBulkDispatchSignalRegistry::default());
        signals.queue_wait_results(&call.channel_id, [Some(BulkDispatchSignal::Declined), None]);
        let use_case = RunBulkDispatch::new(
            deps.calls,
            signals,
            deps.sfu,
            deps.push,
            deps.device_tokens,
            deps.realtime,
            deps.clock,
        );

        use_case
            .execute(RunBulkDispatchCommand {
                call_id: call.id,
                vendor_timeout: Duration::from_millis(1),
            })
            .await
            .unwrap();

        let snapshots = state.bulk_dispatch_state_saves.lock().unwrap();
        assert_eq!(snapshots.len(), 4);
        assert!(snapshots[0].1.queue[0].ring_started_at.is_some());
        assert!(snapshots[2].1.queue[1].ring_started_at.is_some());
        assert_eq!(snapshots[1].1.current_attempt_index, 1);
        assert_eq!(
            snapshots[1].1.queue[0].outcome,
            Some(BulkDispatchOutcome::Declined)
        );
        assert_eq!(snapshots[3].1.current_attempt_index, 2);
        assert_eq!(
            snapshots[3].1.queue[1].outcome,
            Some(BulkDispatchOutcome::TimedOut)
        );
    }
}

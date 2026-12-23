//! [`InitiateCallWorkflow`]: queue busy store calls and launch bulk dispatch.

use std::sync::Arc;
use std::time::Duration;

use kudicall_domain::calls::{CallQueueEntry, CallQueueRequest, Questionnaire};

use super::enqueue_call_if_needed::{
    EnqueueCallIfNeeded, EnqueueCallIfNeededCommand, EnqueueCallIfNeededOutcome,
};
use super::initiate_call::{
    InitiateCall, InitiateCallCommand, InitiateCallOutcome, InitiateCallTarget,
};
use super::run_bulk_dispatch::{RunBulkDispatch, RunBulkDispatchCommand};
use crate::error::UseCaseError;

/// Completes call initiation's queue and bulk-dispatch orchestration.
///
/// Store recipients are resolved once, then the same snapshot is used for the
/// busy-recipient gate and call creation. Bulk dispatch is deliberately
/// best-effort for this rollout: it runs in a detached task after persistence,
/// so a process exit can lose unfinished work and a background failure is
/// logged rather than returned to the initiating caller.
///
/// # Transaction boundary
///
/// Recipient resolution, queue admission, and call initiation are synchronous
/// application operations whose repository adapters own their atomic writes.
/// No transaction spans these operations or any SFU, realtime, or push work.
/// Bulk dispatch starts only after the bulk call is persisted and is never
/// awaited by the request path because a candidate walk can take minutes.
pub struct InitiateCallWorkflow {
    initiate: Arc<InitiateCall>,
    enqueue: Arc<EnqueueCallIfNeeded>,
    bulk_dispatch: Arc<RunBulkDispatch>,
    vendor_timeout: Duration,
}

/// What the complete initiation workflow produced.
#[derive(Debug)]
pub enum InitiateCallWorkflowOutcome {
    /// A call or fanout group was persisted and ringing can proceed.
    Initiated {
        /// The underlying initiation result.
        outcome: InitiateCallOutcome,
    },
    /// Every store recipient was busy, so no call or channel was created.
    Queued {
        /// The persisted queue entry.
        entry: CallQueueEntry,
    },
}

impl InitiateCallWorkflow {
    /// Build the facade with a configured per-candidate bulk ring timeout.
    ///
    /// The server configuration added in D6 supplies `vendor_timeout`; this
    /// layer intentionally has no fallback or magic production value.
    pub fn new(
        initiate: Arc<InitiateCall>,
        enqueue: Arc<EnqueueCallIfNeeded>,
        bulk_dispatch: Arc<RunBulkDispatch>,
        vendor_timeout: Duration,
    ) -> Self {
        Self {
            initiate,
            enqueue,
            bulk_dispatch,
            vendor_timeout,
        }
    }

    /// Queue a busy store call or persist and begin the requested call flow.
    ///
    /// # Transaction boundary
    ///
    /// Direct calls pass through to [`InitiateCall`]. Store calls resolve one
    /// recipient snapshot and complete the queue gate before call persistence.
    /// Bulk calls persist first, then [`RunBulkDispatch`] is spawned and this
    /// method returns immediately. The detached task's failure is logged and
    /// is intentionally not caller-visible because bulk dispatch is
    /// best-effort in this rollout.
    pub async fn execute(
        &self,
        cmd: InitiateCallCommand,
    ) -> Result<InitiateCallWorkflowOutcome, UseCaseError> {
        match &cmd.target {
            InitiateCallTarget::Direct { .. } => self.initiate(cmd).await,
            InitiateCallTarget::StoreFanout { store_id } => {
                let store_id = *store_id;
                let recipients = self
                    .initiate
                    .resolve_store_recipients(store_id, cmd.caller_id)
                    .await?;
                let request = cmd
                    .questionnaire
                    .as_ref()
                    .map(queue_request)
                    .ok_or(UseCaseError::CallQuestionnaireRequired)?;
                match self
                    .enqueue
                    .execute(EnqueueCallIfNeededCommand {
                        store_id,
                        caller_id: cmd.caller_id,
                        recipient_user_ids: recipients.clone(),
                        request,
                    })
                    .await?
                {
                    EnqueueCallIfNeededOutcome::NoQueueNeeded => {
                        let outcome = self
                            .initiate
                            .execute_with_store_recipients(cmd, recipients)
                            .await?;
                        Ok(InitiateCallWorkflowOutcome::Initiated { outcome })
                    }
                    EnqueueCallIfNeededOutcome::Queued { entry } => {
                        Ok(InitiateCallWorkflowOutcome::Queued { entry })
                    }
                }
            }
            InitiateCallTarget::BulkCategory { .. } | InitiateCallTarget::BulkKeyword { .. } => {
                let outcome = self.initiate.execute(cmd).await?;
                let call_id = outcome.calls.first().map(|call| call.id).ok_or_else(|| {
                    kudicall_domain::error::DomainError::Storage(
                        "bulk initiation persisted no call row".to_string(),
                    )
                })?;
                let bulk_dispatch = self.bulk_dispatch.clone();
                let vendor_timeout = self.vendor_timeout;
                // Dropping a Tokio JoinHandle detaches the task; the task owns
                // every value it needs to finish independently of the request.
                drop(tokio::spawn(async move {
                    if let Err(error) = bulk_dispatch
                        .execute(RunBulkDispatchCommand {
                            call_id,
                            vendor_timeout,
                        })
                        .await
                    {
                        tracing::warn!(%error, %call_id, "detached bulk dispatch failed");
                    }
                }));
                Ok(InitiateCallWorkflowOutcome::Initiated { outcome })
            }
        }
    }

    async fn initiate(
        &self,
        cmd: InitiateCallCommand,
    ) -> Result<InitiateCallWorkflowOutcome, UseCaseError> {
        let outcome = self.initiate.execute(cmd).await?;
        Ok(InitiateCallWorkflowOutcome::Initiated { outcome })
    }
}

fn queue_request(questionnaire: &Questionnaire) -> CallQueueRequest {
    CallQueueRequest {
        intent_type: questionnaire.intent_type,
        request_description: questionnaire.request_description.clone(),
        urgency_level: questionnaire.urgency_level,
        is_one_time: questionnaire.is_one_time,
        location_type: questionnaire.location_type,
        frequency_type: questionnaire.frequency_type,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use chrono::{TimeZone, Utc, Weekday};
    use kudicall_common::{CallId, KeywordId, StoreId, TestClock, UserId};
    use kudicall_domain::calls::port::{
        BulkDispatchSignal, BulkDispatchSignalRegistry, StoreCallSettings,
    };
    use kudicall_domain::calls::{
        BulkDispatchCandidate, CallIntentType, CallType, FrequencyType, LocationType,
        Questionnaire, UrgencyLevel,
    };
    use kudicall_domain::commerce::{DayHours, Store, StoreHours, StoreType};
    use kudicall_domain::error::DomainError;

    use super::{InitiateCallWorkflow, InitiateCallWorkflowOutcome};
    use crate::calls::enqueue_call_if_needed::EnqueueCallIfNeeded;
    use crate::calls::initiate_call::{InitiateCall, InitiateCallCommand, InitiateCallTarget};
    use crate::calls::run_bulk_dispatch::RunBulkDispatch;
    use crate::calls::testing::{dependencies, empty_ranking, Dependencies};
    use crate::error::UseCaseError;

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

    fn questionnaire() -> Questionnaire {
        Questionnaire {
            intent_type: CallIntentType::ReadyToBuy,
            request_description: "Need a reliable repair vendor today".to_string(),
            urgency_level: UrgencyLevel::VeryUrgent,
            is_one_time: true,
            location_type: Some(LocationType::Home),
            frequency_type: FrequencyType::Once,
            images: Vec::new(),
        }
    }

    fn store(store_id: StoreId, owner_user_id: UserId) -> Store {
        let days = [
            Weekday::Mon,
            Weekday::Tue,
            Weekday::Wed,
            Weekday::Thu,
            Weekday::Fri,
            Weekday::Sat,
            Weekday::Sun,
        ]
        .into_iter()
        .map(|day_of_week| DayHours {
            day_of_week,
            open_time: None,
            close_time: None,
        })
        .collect();
        Store::new(
            store_id,
            owner_user_id,
            "Fixers".to_string(),
            None,
            StoreType::Service,
            StoreHours::new(days).expect("all weekdays are represented exactly once"),
            Utc.timestamp_opt(1_700_000_000, 0)
                .single()
                .expect("fixed timestamp must be valid"),
        )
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

    fn workflow(
        deps: Dependencies,
        signals: Arc<dyn BulkDispatchSignalRegistry>,
    ) -> InitiateCallWorkflow {
        let initiate = Arc::new(InitiateCall::new(
            deps.calls.clone(),
            deps.stores,
            deps.team_members,
            deps.ranker,
            deps.sfu.clone(),
            deps.push.clone(),
            deps.device_tokens.clone(),
            deps.realtime.clone(),
            deps.clock.clone(),
        ));
        let enqueue = Arc::new(EnqueueCallIfNeeded::new(
            deps.call_queue,
            deps.store_call_settings,
            deps.clock.clone(),
        ));
        let bulk_dispatch = Arc::new(RunBulkDispatch::new(
            deps.calls,
            signals,
            deps.sfu,
            deps.push,
            deps.device_tokens,
            deps.realtime,
            deps.clock,
        ));
        InitiateCallWorkflow::new(initiate, enqueue, bulk_dispatch, Duration::from_secs(30))
    }

    fn command(caller_id: UserId, target: InitiateCallTarget) -> InitiateCallCommand {
        InitiateCallCommand {
            caller_id,
            target,
            call_type: CallType::Audio,
            questionnaire: None,
            ranking: empty_ranking(),
        }
    }

    async fn wait_until_registered(signals: &BlockingSignalRegistry) {
        for _ in 0..1_000 {
            if signals.registered.load(Ordering::SeqCst) {
                return;
            }
            tokio::task::yield_now().await;
        }
        panic!("detached bulk dispatch did not register its signal channel");
    }

    fn initiated_call_id(outcome: InitiateCallWorkflowOutcome) -> CallId {
        let InitiateCallWorkflowOutcome::Initiated { outcome } = outcome else {
            panic!("expected an initiated call");
        };
        outcome.calls[0].id
    }

    #[tokio::test]
    async fn direct_calls_pass_through_without_queue_or_dispatch() {
        let caller_id = UserId::generate();
        let callee_id = UserId::generate();
        let (deps, state) = dependencies(clock());
        let signals = Arc::new(BlockingSignalRegistry::default());
        let use_case = workflow(deps, signals.clone());

        let outcome = use_case
            .execute(command(
                caller_id,
                InitiateCallTarget::Direct {
                    callee_user_id: callee_id,
                },
            ))
            .await
            .unwrap();

        assert_eq!(state.calls.lock().unwrap().len(), 1);
        assert!(state.call_queue_entries.lock().unwrap().is_empty());
        assert!(!signals.registered.load(Ordering::SeqCst));
        let call_id = initiated_call_id(outcome);
        assert_eq!(state.calls.lock().unwrap()[0].id, call_id);
    }

    #[tokio::test]
    async fn available_store_recipient_proceeds_to_call_creation() {
        let caller_id = UserId::generate();
        let owner_id = UserId::generate();
        let store_id = StoreId::generate();
        let (deps, state) = dependencies(clock());
        state.stores.lock().unwrap().push(store(store_id, owner_id));
        let use_case = workflow(deps, Arc::new(BlockingSignalRegistry::default()));
        let mut cmd = command(caller_id, InitiateCallTarget::StoreFanout { store_id });
        cmd.questionnaire = Some(questionnaire());

        let outcome = use_case.execute(cmd).await.unwrap();

        assert!(matches!(
            outcome,
            InitiateCallWorkflowOutcome::Initiated { ref outcome } if outcome.calls.len() == 1
        ));
        assert_eq!(state.calls.lock().unwrap().len(), 1);
        assert!(state.call_queue_entries.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn busy_store_is_queued_without_creating_a_call() {
        let caller_id = UserId::generate();
        let owner_id = UserId::generate();
        let store_id = StoreId::generate();
        let (deps, state) = dependencies(clock());
        state.stores.lock().unwrap().push(store(store_id, owner_id));
        state.busy_recipients.lock().unwrap().insert(owner_id);
        state.store_call_settings.lock().unwrap().insert(
            store_id,
            StoreCallSettings {
                call_waiting_enabled: true,
                queue_enabled: true,
                max_queue_size: 3,
                queue_timeout_seconds: 90,
            },
        );
        let use_case = workflow(deps, Arc::new(BlockingSignalRegistry::default()));
        let mut cmd = command(caller_id, InitiateCallTarget::StoreFanout { store_id });
        cmd.questionnaire = Some(questionnaire());

        let outcome = use_case.execute(cmd).await.unwrap();

        assert!(matches!(
            outcome,
            InitiateCallWorkflowOutcome::Queued { ref entry }
                if entry.store_id == store_id && entry.caller_id == caller_id
        ));
        assert!(state.calls.lock().unwrap().is_empty());
        assert_eq!(state.call_queue_entries.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn busy_store_with_call_waiting_disabled_surfaces_the_gate_error() {
        let caller_id = UserId::generate();
        let owner_id = UserId::generate();
        let store_id = StoreId::generate();
        let (deps, state) = dependencies(clock());
        state.stores.lock().unwrap().push(store(store_id, owner_id));
        state.busy_recipients.lock().unwrap().insert(owner_id);
        state.store_call_settings.lock().unwrap().insert(
            store_id,
            StoreCallSettings {
                call_waiting_enabled: false,
                queue_enabled: true,
                max_queue_size: 3,
                queue_timeout_seconds: 90,
            },
        );
        let use_case = workflow(deps, Arc::new(BlockingSignalRegistry::default()));
        let mut cmd = command(caller_id, InitiateCallTarget::StoreFanout { store_id });
        cmd.questionnaire = Some(questionnaire());

        let error = use_case.execute(cmd).await.unwrap_err();

        assert!(matches!(error, UseCaseError::CallWaitingDisabled));
        assert!(state.calls.lock().unwrap().is_empty());
        assert!(state.call_queue_entries.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn busy_store_with_queue_disabled_surfaces_the_gate_error() {
        let caller_id = UserId::generate();
        let owner_id = UserId::generate();
        let store_id = StoreId::generate();
        let (deps, state) = dependencies(clock());
        state.stores.lock().unwrap().push(store(store_id, owner_id));
        state.busy_recipients.lock().unwrap().insert(owner_id);
        state.store_call_settings.lock().unwrap().insert(
            store_id,
            StoreCallSettings {
                call_waiting_enabled: true,
                queue_enabled: false,
                max_queue_size: 3,
                queue_timeout_seconds: 90,
            },
        );
        let use_case = workflow(deps, Arc::new(BlockingSignalRegistry::default()));
        let mut cmd = command(caller_id, InitiateCallTarget::StoreFanout { store_id });
        cmd.questionnaire = Some(questionnaire());

        let error = use_case.execute(cmd).await.unwrap_err();

        assert!(matches!(error, UseCaseError::CallQueueDisabled));
        assert!(state.calls.lock().unwrap().is_empty());
        assert!(state.call_queue_entries.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn bulk_category_returns_while_detached_dispatch_is_waiting() {
        let caller_id = UserId::generate();
        let (deps, state) = dependencies(clock());
        state
            .candidates
            .lock()
            .unwrap()
            .push(candidate(UserId::generate()));
        let signals = Arc::new(BlockingSignalRegistry::default());
        let use_case = workflow(deps, signals.clone());
        let mut cmd = command(
            caller_id,
            InitiateCallTarget::BulkCategory { category_id: 41 },
        );
        cmd.questionnaire = Some(questionnaire());

        let outcome = use_case.execute(cmd).await.unwrap();
        let call_id = initiated_call_id(outcome);
        wait_until_registered(&signals).await;

        assert_eq!(state.calls.lock().unwrap()[0].id, call_id);
    }

    #[tokio::test]
    async fn bulk_keyword_returns_while_detached_dispatch_is_waiting() {
        let caller_id = UserId::generate();
        let keyword_id = KeywordId::generate();
        let (deps, state) = dependencies(clock());
        state
            .candidates
            .lock()
            .unwrap()
            .push(candidate(UserId::generate()));
        let signals = Arc::new(BlockingSignalRegistry::default());
        let use_case = workflow(deps, signals.clone());
        let mut cmd = command(caller_id, InitiateCallTarget::BulkKeyword { keyword_id });
        cmd.questionnaire = Some(questionnaire());

        let outcome = use_case.execute(cmd).await.unwrap();
        let call_id = initiated_call_id(outcome);
        wait_until_registered(&signals).await;

        assert_eq!(state.calls.lock().unwrap()[0].id, call_id);
    }
}

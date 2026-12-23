//! [`TriggerPstnFallback`]: dial a callee's phone via LiveKit SIP when they
//! are unreachable over WebRTC. Mirrors `pstn_fallback_service.rs`'s dedup +
//! SIM-selection policy; the actual dial-out is `SfuProvider::dial_out_pstn`
//! (sub-step C's adapter).

use std::sync::Arc;

use kudicall_common::{Clock, UserId};
use kudicall_domain::calls::port::{
    CallRepository, OfflineCallClaimOutcome, PstnDispatchGuard, SfuProvider,
};
use kudicall_domain::calls::{Call, CallStatus, DispatchKind};
use kudicall_domain::error::DomainError;
use kudicall_domain::identity::port::UserRepository;
use kudicall_domain::identity::UserStatus;

use crate::error::UseCaseError;

/// A request to trigger PSTN fallback for one callee on one call.
pub struct TriggerPstnFallbackCommand {
    /// Authenticated caller who owns the channel.
    pub actor_id: UserId,
    /// The channel the callee is not answering on.
    pub channel_id: String,
    /// Who to dial.
    pub callee_user_id: UserId,
}

/// What triggering fallback produced. `None` when the trigger was skipped
/// (a duplicate attempt within the dedup window) — mirrors legacy's
/// `Ok(None)`, which is a real, expected outcome, not an error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PstnFallbackReceipt {
    /// The LiveKit room name the callee was dialed into.
    pub room_name: String,
}

/// Dials a callee's phone via PSTN when WebRTC delivery has not reached
/// them.
pub struct TriggerPstnFallback {
    calls: Arc<dyn CallRepository>,
    users: Arc<dyn UserRepository>,
    guard: Arc<dyn PstnDispatchGuard>,
    sfu: Arc<dyn SfuProvider>,
    clock: Arc<dyn Clock>,
}

impl TriggerPstnFallback {
    /// Build the use case.
    pub fn new(
        calls: Arc<dyn CallRepository>,
        users: Arc<dyn UserRepository>,
        guard: Arc<dyn PstnDispatchGuard>,
        sfu: Arc<dyn SfuProvider>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            calls,
            users,
            guard,
            sfu,
            clock,
        }
    }

    /// Attempt PSTN fallback for `cmd`.
    ///
    /// # Transaction boundary
    ///
    /// Call and identity reads precede an atomic Redis dedup, daily-budget and SIM
    /// reservation. State is read again before SIP dial-out, outside any database
    /// transaction. A provider failure retains the claim to bound retries.
    ///
    /// # Errors
    ///
    /// - [`DomainError::CallNotFound`] if `cmd.channel_id` does not resolve.
    /// - [`UseCaseError::NoSimAvailable`] if every configured SIM trunk is
    ///   at its concurrent-call cap.
    ///
    /// A duplicate attempt for the same `(channel_id, callee_user_id)`
    /// within the dedup window returns `Ok(None)`, not an error — mirrors
    /// legacy's idempotent skip. The target must have an active, phone-verified account.
    pub async fn execute(
        &self,
        cmd: TriggerPstnFallbackCommand,
    ) -> Result<Option<PstnFallbackReceipt>, UseCaseError> {
        self.authorize(&cmd).await?;
        let callee = self
            .users
            .find_by_id(cmd.callee_user_id)
            .await?
            .filter(|user| user.status == UserStatus::Active && user.phone_verified)
            .ok_or(DomainError::CallNotFound)?;
        let day = self.clock.now().format("%Y-%m-%d").to_string();
        let outcome = self
            .guard
            .claim_registered_call(
                &cmd.channel_id,
                cmd.callee_user_id,
                cmd.actor_id,
                callee.phone.as_str(),
                &day,
            )
            .await?;
        let sim = match outcome {
            OfflineCallClaimOutcome::Reserved { sim } => sim,
            OfflineCallClaimOutcome::Duplicate => return Ok(None),
            OfflineCallClaimOutcome::NoSimAvailable => return Err(UseCaseError::NoSimAvailable),
            OfflineCallClaimOutcome::CallerRateLimited => {
                return Err(UseCaseError::OfflineCallerRateLimited)
            }
            OfflineCallClaimOutcome::TargetRateLimited => {
                return Err(UseCaseError::OfflineTargetRateLimited)
            }
        };
        // Recheck after the Redis round trip: acceptance or cancellation may have won.
        // Keep the claim on failure so retries cannot amplify provider attempts.
        self.authorize(&cmd).await?;

        let room_name = self
            .sfu
            .dial_out_pstn(&cmd.channel_id, callee.phone.as_str(), &sim)
            .await?;

        Ok(Some(PstnFallbackReceipt { room_name }))
    }
    async fn authorize(&self, cmd: &TriggerPstnFallbackCommand) -> Result<(), UseCaseError> {
        let calls = self.calls.find_by_channel_id(&cmd.channel_id).await?;
        if calls.is_empty() {
            return Err(DomainError::CallNotFound.into());
        }
        if cmd.actor_id == cmd.callee_user_id
            || calls.iter().any(|call| call.caller_id != cmd.actor_id)
        {
            return Err(UseCaseError::NotACallParticipant);
        }
        if calls
            .iter()
            .any(|call| matches!(call.status, CallStatus::Accepted | CallStatus::Ended))
        {
            return Err(UseCaseError::StaleDispatchAttempt);
        }
        if !calls.iter().any(|call| eligible(call, cmd.callee_user_id)) {
            return Err(UseCaseError::StaleDispatchAttempt);
        }
        Ok(())
    }
}

fn eligible(call: &Call, callee: UserId) -> bool {
    call.status == CallStatus::Ringing
        && match &call.dispatch {
            DispatchKind::Direct { callee_user_id }
            | DispatchKind::StoreFanout { callee_user_id, .. } => *callee_user_id == callee,
            DispatchKind::Bulk { state, .. } => state.current().is_some_and(|candidate| {
                candidate.user_ids.contains(&callee)
                    && candidate.ring_started_at.is_some()
                    && candidate.ring_ended_at.is_none()
                    && candidate.outcome.is_none()
            }),
            DispatchKind::Routed => false,
        }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::{TimeZone, Utc};
    use kudicall_common::{CallId, StoreId, TestClock, UserId};
    use kudicall_domain::calls::port::ClaimAndReserveSimOutcome;
    use kudicall_domain::calls::{Call, CallType, DispatchKind};
    use kudicall_domain::identity::{PhoneNumber, User};

    use super::{TriggerPstnFallback, TriggerPstnFallbackCommand};
    use crate::calls::testing::{dependencies, FakePstnDispatchGuard};
    use crate::error::UseCaseError;

    fn timestamp(seconds: i64) -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(seconds, 0).single().unwrap()
    }

    fn clock() -> Arc<TestClock> {
        Arc::new(TestClock::new(timestamp(1_700_000_000)))
    }

    fn call(caller_id: UserId, callee_user_id: UserId) -> Call {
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

    fn user(id: UserId, phone: &str) -> User {
        User::register(
            id,
            PhoneNumber::parse(phone).unwrap(),
            timestamp(1_700_000_000),
        )
    }

    #[tokio::test]
    async fn a_first_attempt_dials_and_returns_a_room_name() {
        let callee_id = UserId::generate();
        let existing_call = call(UserId::generate(), callee_id);
        let (deps, state) = dependencies(clock());
        deps.calls.create(&existing_call).await.unwrap();
        state
            .users
            .lock()
            .unwrap()
            .push(user(callee_id, "+2348012345678"));
        let guard = Arc::new(FakePstnDispatchGuard {
            outcome: ClaimAndReserveSimOutcome::Reserved {
                sim: "sim-1".to_string(),
            },
        });
        let use_case = TriggerPstnFallback::new(deps.calls, deps.users, guard, deps.sfu, clock());

        let receipt = use_case
            .execute(TriggerPstnFallbackCommand {
                actor_id: existing_call.caller_id,
                channel_id: existing_call.channel_id.clone(),
                callee_user_id: callee_id,
            })
            .await
            .unwrap();

        assert_eq!(
            receipt.map(|r| r.room_name),
            Some(existing_call.channel_id.clone())
        );
        assert_eq!(
            *state.pstn_dial_outs.lock().unwrap(),
            [(
                existing_call.channel_id,
                "+2348012345678".to_string(),
                "sim-1".to_string(),
            )]
        );
    }

    #[tokio::test]
    async fn a_duplicate_attempt_within_the_dedup_window_is_a_silent_skip() {
        let callee_id = UserId::generate();
        let existing_call = call(UserId::generate(), callee_id);
        let (deps, state) = dependencies(clock());
        deps.calls.create(&existing_call).await.unwrap();
        state
            .users
            .lock()
            .unwrap()
            .push(user(callee_id, "+2348012345678"));
        let guard = Arc::new(FakePstnDispatchGuard {
            outcome: ClaimAndReserveSimOutcome::Duplicate,
        });
        let use_case = TriggerPstnFallback::new(deps.calls, deps.users, guard, deps.sfu, clock());

        let receipt = use_case
            .execute(TriggerPstnFallbackCommand {
                actor_id: existing_call.caller_id,
                channel_id: existing_call.channel_id,
                callee_user_id: callee_id,
            })
            .await
            .unwrap();

        assert_eq!(receipt, None);
        assert!(state.pstn_dial_outs.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn no_sim_available_is_refused() {
        let callee_id = UserId::generate();
        let existing_call = call(UserId::generate(), callee_id);
        let (deps, state) = dependencies(clock());
        deps.calls.create(&existing_call).await.unwrap();
        state
            .users
            .lock()
            .unwrap()
            .push(user(callee_id, "+2348012345678"));
        let guard = Arc::new(FakePstnDispatchGuard {
            outcome: ClaimAndReserveSimOutcome::NoSimAvailable,
        });
        let use_case = TriggerPstnFallback::new(deps.calls, deps.users, guard, deps.sfu, clock());

        let error = use_case
            .execute(TriggerPstnFallbackCommand {
                actor_id: existing_call.caller_id,
                channel_id: existing_call.channel_id,
                callee_user_id: callee_id,
            })
            .await
            .unwrap_err();

        assert!(matches!(error, UseCaseError::NoSimAvailable));
        assert!(state.pstn_dial_outs.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn an_unknown_channel_is_refused() {
        let (deps, _state) = dependencies(clock());
        let guard = Arc::new(FakePstnDispatchGuard {
            outcome: ClaimAndReserveSimOutcome::Reserved {
                sim: "sim-1".to_string(),
            },
        });
        let use_case = TriggerPstnFallback::new(deps.calls, deps.users, guard, deps.sfu, clock());

        let error = use_case
            .execute(TriggerPstnFallbackCommand {
                actor_id: UserId::generate(),
                channel_id: "missing".to_string(),
                callee_user_id: UserId::generate(),
            })
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            UseCaseError::Domain(kudicall_domain::error::DomainError::CallNotFound)
        ));
    }
    struct RejectReservation;
    #[async_trait::async_trait]
    impl kudicall_domain::calls::port::PstnDispatchGuard for RejectReservation {
        async fn claim_and_reserve(
            &self,
            _: &str,
            _: UserId,
        ) -> Result<ClaimAndReserveSimOutcome, kudicall_domain::DomainError> {
            panic!("unauthorized reservation")
        }
        async fn claim_registered_call(
            &self,
            _: &str,
            _: UserId,
            _: UserId,
            _: &str,
            _: &str,
        ) -> Result<
            kudicall_domain::calls::port::OfflineCallClaimOutcome,
            kudicall_domain::DomainError,
        > {
            panic!("invalid requests must not reserve capacity or consume budgets")
        }
        async fn claim_offline_call(
            &self,
            _: &str,
            _: UserId,
            _: &str,
            _: &str,
        ) -> Result<
            kudicall_domain::calls::port::OfflineCallClaimOutcome,
            kudicall_domain::DomainError,
        > {
            panic!("wrong call path")
        }
    }

    #[tokio::test]
    async fn invalid_actor_target_state_or_account_never_reserves_or_dials() {
        use kudicall_domain::calls::CallStatus;
        for scenario in 0..13 {
            let caller = UserId::generate();
            let callee = UserId::generate();
            let mut row = call(caller, callee);
            let mut account = user(callee, "+2348012345678");
            let mut cmd = TriggerPstnFallbackCommand {
                actor_id: caller,
                channel_id: row.channel_id.clone(),
                callee_user_id: callee,
            };
            match scenario {
                0 => cmd.actor_id = UserId::generate(),
                1 => cmd.actor_id = callee,
                2 => cmd.callee_user_id = UserId::generate(),
                3 => row.status = CallStatus::Accepted,
                4 => row.status = CallStatus::Declined,
                5 => row.status = CallStatus::Missed,
                6 => row.status = CallStatus::Ended,
                7 => account.phone_verified = false,
                8 => account.status = kudicall_domain::identity::UserStatus::Inactive,
                9 => row.dispatch = DispatchKind::Routed,
                10..=12 => {}
                _ => unreachable!(),
            }
            let (deps, state) = dependencies(clock());
            deps.calls.create(&row).await.unwrap();
            if scenario != 10 {
                state.users.lock().unwrap().push(account);
            }
            if scenario >= 11 {
                let mut sibling = call(caller, UserId::generate());
                if scenario == 11 {
                    sibling.status = CallStatus::Accepted;
                } else {
                    sibling.caller_id = UserId::generate();
                }
                deps.calls.create(&sibling).await.unwrap();
            }
            let uc = TriggerPstnFallback::new(
                deps.calls,
                deps.users,
                Arc::new(RejectReservation),
                deps.sfu,
                clock(),
            );
            assert!(uc.execute(cmd).await.is_err(), "scenario {scenario}");
            assert!(state.pstn_dial_outs.lock().unwrap().is_empty());
        }
    }

    #[test]
    fn bulk_membership_requires_an_unsettled_current_ringing_attempt() {
        use kudicall_domain::calls::{BulkDispatchCandidate, BulkDispatchState, BulkTarget};
        let callee = UserId::generate();
        let mut row = call(UserId::generate(), callee);
        let candidate = BulkDispatchCandidate {
            store_id: StoreId::generate(),
            user_ids: vec![callee],
            relevance_score: rust_decimal::Decimal::ONE,
            outcome: None,
            ring_started_at: None,
            ring_ended_at: None,
        };
        let mut state = BulkDispatchState {
            queue: vec![candidate],
            current_attempt_index: 0,
        };
        row.dispatch = DispatchKind::Bulk {
            target: BulkTarget::Category(1),
            state: state.clone(),
        };
        assert!(!super::eligible(&row, callee));
        state.mark_current_ringing(timestamp(1_700_000_000));
        row.dispatch = DispatchKind::Bulk {
            target: BulkTarget::Category(1),
            state: state.clone(),
        };
        assert!(super::eligible(&row, callee));
        assert!(!super::eligible(&row, UserId::generate()));
        state.record_outcome(
            kudicall_domain::calls::BulkDispatchOutcome::TimedOut,
            timestamp(1_700_000_010),
        );
        row.dispatch = DispatchKind::Bulk {
            target: BulkTarget::Category(1),
            state,
        };
        assert!(!super::eligible(&row, callee));
    }
    struct AcceptDuringReservation(Arc<crate::calls::testing::State>);
    #[async_trait::async_trait]
    impl kudicall_domain::calls::port::PstnDispatchGuard for AcceptDuringReservation {
        async fn claim_and_reserve(
            &self,
            _: &str,
            _: UserId,
        ) -> Result<ClaimAndReserveSimOutcome, kudicall_domain::DomainError> {
            panic!("wrong path")
        }
        async fn claim_offline_call(
            &self,
            _: &str,
            _: UserId,
            _: &str,
            _: &str,
        ) -> Result<
            kudicall_domain::calls::port::OfflineCallClaimOutcome,
            kudicall_domain::DomainError,
        > {
            panic!("wrong path")
        }
        async fn claim_registered_call(
            &self,
            _: &str,
            _: UserId,
            _: UserId,
            _: &str,
            _: &str,
        ) -> Result<
            kudicall_domain::calls::port::OfflineCallClaimOutcome,
            kudicall_domain::DomainError,
        > {
            self.0.calls.lock().unwrap()[0].status = kudicall_domain::calls::CallStatus::Accepted;
            Ok(
                kudicall_domain::calls::port::OfflineCallClaimOutcome::Reserved {
                    sim: "sim-1".into(),
                },
            )
        }
    }

    #[tokio::test]
    async fn acceptance_during_reservation_prevents_dial_out() {
        let callee = UserId::generate();
        let row = call(UserId::generate(), callee);
        let (deps, state) = dependencies(clock());
        deps.calls.create(&row).await.unwrap();
        state
            .users
            .lock()
            .unwrap()
            .push(user(callee, "+2348012345678"));
        let guard = Arc::new(AcceptDuringReservation(state.clone()));
        let uc = TriggerPstnFallback::new(deps.calls, deps.users, guard, deps.sfu, clock());
        let result = uc
            .execute(TriggerPstnFallbackCommand {
                actor_id: row.caller_id,
                channel_id: row.channel_id,
                callee_user_id: callee,
            })
            .await;
        assert!(matches!(result, Err(UseCaseError::StaleDispatchAttempt)));
        assert!(state.pstn_dial_outs.lock().unwrap().is_empty());
    }
}

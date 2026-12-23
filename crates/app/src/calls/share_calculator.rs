//! Ephemeral calculator sharing authorized by accepted call legs.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::calls::port::CallRepository;
use kudicall_domain::calls::CallStatus;
use kudicall_domain::error::DomainError;
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};

use crate::error::UseCaseError;

/// Maximum expression display length in Unicode scalar values.
pub const MAX_CALCULATOR_EXPRESSION_LEN: usize = 512;
/// Maximum result display length in Unicode scalar values.
pub const MAX_CALCULATOR_RESULT_LEN: usize = 128;

/// Display data plus an explicit call scope and authenticated sender.
pub struct ShareCalculatorCommand {
    /// Call UUID or signaling channel identifier supplied in the URL.
    pub call_id: String,
    /// Authenticated actor, never taken from the request body.
    pub sender_user_id: UserId,
    /// Untrusted expression display text; the server does not evaluate it.
    pub expression: String,
    /// Untrusted result display text; no ledger operation uses it.
    pub result: String,
}

/// Publish display text only to the actual participants of accepted call legs.
pub struct ShareCalculator {
    calls: Arc<dyn CallRepository>,
    realtime: Arc<dyn RealtimePublisher>,
}

impl ShareCalculator {
    /// Construct the read-only authorization and best-effort delivery use case.
    pub fn new(calls: Arc<dyn CallRepository>, realtime: Arc<dyn RealtimePublisher>) -> Self {
        Self { calls, realtime }
    }

    /// Authorize and publish to each accepted participant, including the sender.
    ///
    /// # Transaction boundary
    ///
    /// No transaction or persistence is performed. Accepted call legs are read
    /// before publishing; delivery is best-effort and can race a later hangup.
    /// Bulk candidate lists and presence rows do not establish who accepted.
    /// A bulk call can share only when accepted Direct/StoreFanout legs identify
    /// its real participants; otherwise it fails closed.
    pub async fn execute(&self, command: ShareCalculatorCommand) -> Result<(), UseCaseError> {
        if command.expression.trim().is_empty()
            || command.result.trim().is_empty()
            || command.expression.chars().count() > MAX_CALCULATOR_EXPRESSION_LEN
            || command.result.chars().count() > MAX_CALCULATOR_RESULT_LEN
        {
            return Err(UseCaseError::InvalidCalculatorShare);
        }
        let channel_id = self
            .calls
            .resolve_channel_id(&command.call_id)
            .await?
            .ok_or(DomainError::CallNotFound)?;
        let calls = self.calls.find_by_channel_id(&channel_id).await?;
        if calls.is_empty() {
            return Err(DomainError::CallNotFound.into());
        }
        let mut recipients = Vec::new();
        for call in calls
            .iter()
            .filter(|call| call.status == CallStatus::Accepted)
        {
            // Only fixed accepted legs identify the winner. A bulk queue contains
            // historical and future candidates, including teammates who lost.
            if let Some(callee) = call.dispatch_callee() {
                for participant in [call.caller_id, callee] {
                    if !recipients.contains(&participant) {
                        recipients.push(participant);
                    }
                }
            }
        }
        if recipients.is_empty() {
            if calls
                .iter()
                .all(|call| !matches!(call.status, CallStatus::Accepted | CallStatus::Ringing))
            {
                return Err(UseCaseError::CallAlreadyTerminal {
                    status: calls[0].status,
                });
            }
            return Err(UseCaseError::CallNotAccepted);
        }
        if !recipients.contains(&command.sender_user_id) {
            return Err(UseCaseError::NotACallParticipant);
        }
        let event = RealtimeEvent::CalculatorShared {
            channel_id,
            sender_user_id: command.sender_user_id,
            expression: command.expression,
            result: command.result,
        };
        for recipient in recipients {
            // Ephemeral display delivery must not fail an otherwise authorized request.
            if let Err(error) = self.realtime.publish(recipient, event.clone()).await {
                tracing::warn!(%error, "failed to publish calculator share");
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::calls::testing::dependencies;
    use chrono::{TimeZone, Utc};
    use kudicall_common::{CallId, StoreId, TestClock};
    use kudicall_domain::calls::{BulkDispatchState, BulkTarget, Call, CallType, DispatchKind};

    fn call(dispatch: DispatchKind) -> Call {
        Call::new(
            CallId::generate(),
            UserId::generate(),
            dispatch,
            CallType::Audio,
            "calculator-channel".into(),
            Utc.timestamp_opt(1_700_000_000, 0).single().unwrap(),
        )
    }
    fn command(call: &Call, sender_user_id: UserId) -> ShareCalculatorCommand {
        ShareCalculatorCommand {
            call_id: call.id.to_string(),
            sender_user_id,
            expression: "12 + 3".into(),
            result: "15".into(),
        }
    }

    #[tokio::test]
    async fn accepted_fanout_only_reaches_caller_and_winner_with_sender_echo() {
        let winner = UserId::generate();
        let loser = UserId::generate();
        let mut accepted = call(DispatchKind::StoreFanout {
            store_id: StoreId::generate(),
            callee_user_id: winner,
        });
        accepted.accept(accepted.created_at).unwrap();
        let mut losing = accepted.clone();
        losing.id = CallId::generate();
        losing.status = CallStatus::Missed;
        losing.dispatch = DispatchKind::Direct {
            callee_user_id: loser,
        };
        let (deps, state) = dependencies(Arc::new(TestClock::new(accepted.created_at)));
        state
            .calls
            .lock()
            .unwrap()
            .extend([accepted.clone(), losing]);
        let uc = ShareCalculator::new(deps.calls, deps.realtime);
        uc.execute(command(&accepted, winner)).await.unwrap();
        {
            let events = state.realtime.lock().unwrap();
            assert_eq!(events.len(), 2);
            assert!(events.iter().any(|(id, _)| *id == accepted.caller_id));
            assert!(events.iter().any(|(id, _)| *id == winner));
            assert!(events.iter().all(|(id, event)| *id != loser && matches!(event,
            RealtimeEvent::CalculatorShared { channel_id, sender_user_id, expression, result }
            if channel_id == &accepted.channel_id && *sender_user_id == winner && expression == "12 + 3" && result == "15")));
        }
        assert!(matches!(
            uc.execute(command(&accepted, loser)).await,
            Err(UseCaseError::NotACallParticipant)
        ));
        assert_eq!(state.calls.lock().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn ringing_terminal_and_unresolved_bulk_cannot_share() {
        for status in [CallStatus::Ringing, CallStatus::Ended, CallStatus::Accepted] {
            let dispatch = if status == CallStatus::Accepted {
                DispatchKind::Bulk {
                    target: BulkTarget::Category(1),
                    state: BulkDispatchState {
                        queue: vec![],
                        current_attempt_index: 0,
                    },
                }
            } else {
                DispatchKind::Direct {
                    callee_user_id: UserId::generate(),
                }
            };
            let mut call = call(dispatch);
            call.status = status;
            let (deps, state) = dependencies(Arc::new(TestClock::new(call.created_at)));
            state.calls.lock().unwrap().push(call.clone());
            let uc = ShareCalculator::new(deps.calls, deps.realtime);
            assert!(uc.execute(command(&call, call.caller_id)).await.is_err());
            assert!(state.realtime.lock().unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn accepted_direct_rejects_stranger_and_invalid_display_before_delivery() {
        let mut call = call(DispatchKind::Direct {
            callee_user_id: UserId::generate(),
        });
        call.accept(call.created_at).unwrap();
        let (deps, state) = dependencies(Arc::new(TestClock::new(call.created_at)));
        state.calls.lock().unwrap().push(call.clone());
        let uc = ShareCalculator::new(deps.calls, deps.realtime);
        assert!(matches!(
            uc.execute(command(&call, UserId::generate())).await,
            Err(UseCaseError::NotACallParticipant)
        ));
        for (expression, result) in [
            (" ".into(), "15".into()),
            ("x".repeat(513), "15".into()),
            ("12".into(), "x".repeat(129)),
            ("12".into(), "\t".into()),
        ] {
            let mut cmd = command(&call, call.caller_id);
            cmd.expression = expression;
            cmd.result = result;
            assert!(matches!(
                uc.execute(cmd).await,
                Err(UseCaseError::InvalidCalculatorShare)
            ));
        }
        assert!(state.realtime.lock().unwrap().is_empty());
    }
    #[tokio::test]
    async fn bulk_queue_members_and_presence_do_not_grant_access_to_an_accepted_leg() {
        use kudicall_domain::calls::{BulkDispatchCandidate, BulkDispatchOutcome};
        let winner = UserId::generate();
        let excluded = UserId::generate();
        let mut leg = call(DispatchKind::Direct {
            callee_user_id: winner,
        });
        leg.accept(leg.created_at).unwrap();
        let mut bulk = leg.clone();
        bulk.id = CallId::generate();
        bulk.dispatch = DispatchKind::Bulk {
            target: BulkTarget::Category(1),
            state: BulkDispatchState {
                queue: vec![BulkDispatchCandidate {
                    store_id: StoreId::generate(),
                    user_ids: vec![winner, excluded],
                    relevance_score: rust_decimal::Decimal::ONE,
                    outcome: Some(BulkDispatchOutcome::Accepted),
                    ring_started_at: Some(leg.created_at),
                    ring_ended_at: Some(leg.created_at),
                }],
                current_attempt_index: 0,
            },
        };
        let (deps, state) = dependencies(Arc::new(TestClock::new(leg.created_at)));
        state
            .calls
            .lock()
            .unwrap()
            .extend([bulk.clone(), leg.clone()]);
        deps.call_participants
            .connect(
                kudicall_common::CallParticipantId::generate(),
                &leg.channel_id,
                excluded,
                leg.created_at,
            )
            .await
            .unwrap();
        let uc = ShareCalculator::new(deps.calls, deps.realtime);
        assert!(matches!(
            uc.execute(command(&bulk, excluded)).await,
            Err(UseCaseError::NotACallParticipant)
        ));
        uc.execute(command(&bulk, winner)).await.unwrap();
        assert_eq!(state.realtime.lock().unwrap().len(), 2);
        assert!(state
            .realtime
            .lock()
            .unwrap()
            .iter()
            .all(|(id, _)| *id != excluded));
        // Even an accepted candidate with one remaining user is not authoritative
        // winner identity: the bulk persistence does not retain accepted_by.
        state.calls.lock().unwrap().retain(|row| row.id == bulk.id);
        assert!(matches!(
            uc.execute(command(&bulk, winner)).await,
            Err(UseCaseError::CallNotAccepted)
        ));
    }

    struct FailingPublisher(std::sync::atomic::AtomicUsize);
    #[async_trait::async_trait]
    impl RealtimePublisher for FailingPublisher {
        async fn publish(
            &self,
            _recipient: UserId,
            _event: RealtimeEvent,
        ) -> Result<(), DomainError> {
            self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Err(DomainError::Storage("transport unavailable".into()))
        }
    }

    #[tokio::test]
    async fn delivery_failure_remains_best_effort_and_attempts_each_participant() {
        let mut call = call(DispatchKind::Direct {
            callee_user_id: UserId::generate(),
        });
        call.accept(call.created_at).unwrap();
        let (deps, state) = dependencies(Arc::new(TestClock::new(call.created_at)));
        state.calls.lock().unwrap().push(call.clone());
        let publisher = Arc::new(FailingPublisher(std::sync::atomic::AtomicUsize::new(0)));
        let uc = ShareCalculator::new(deps.calls, publisher.clone());
        uc.execute(command(&call, call.caller_id)).await.unwrap();
        assert_eq!(publisher.0.load(std::sync::atomic::Ordering::SeqCst), 2);
        assert_eq!(state.calls.lock().unwrap()[0], call);
    }
}

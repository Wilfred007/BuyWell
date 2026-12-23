//! [`LeaveCall`]: disconnect live presence and close an empty call.

use std::sync::Arc;

use kudicall_common::{Clock, UserId};
use kudicall_domain::calls::port::{CallParticipantRepository, CallRepository};
use kudicall_domain::calls::CallParticipant;

use super::end_call::{EndCall, EndCallCommand};
use super::participant_access::resolve_authorized_channel;
use crate::error::UseCaseError;

/// Request to leave one call channel.
pub struct LeaveCallCommand {
    /// Call UUID or signaling channel identifier.
    pub call_id: String,
    /// Authenticated participant leaving the channel.
    pub user_id: UserId,
}

/// Disconnects one participant and ends a now-empty live channel.
pub struct LeaveCall {
    calls: Arc<dyn CallRepository>,
    participants: Arc<dyn CallParticipantRepository>,
    end_call: Arc<EndCall>,
    clock: Arc<dyn Clock>,
}

impl LeaveCall {
    /// Build the use case.
    pub fn new(
        calls: Arc<dyn CallRepository>,
        participants: Arc<dyn CallParticipantRepository>,
        end_call: Arc<EndCall>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            calls,
            participants,
            end_call,
            clock,
        }
    }

    /// Disconnect the actor, ending the call when nobody remains connected.
    ///
    /// # Transaction boundary
    ///
    /// The presence adapter updates and counts under one transaction. Call
    /// termination follows through the existing atomic `EndCall` boundary;
    /// it is intentionally separate because presence and lifecycle remain
    /// independently retryable and termination is already idempotent-aware.
    pub async fn execute(
        &self,
        command: LeaveCallCommand,
    ) -> Result<CallParticipant, UseCaseError> {
        let (channel_id, _) =
            resolve_authorized_channel(self.calls.as_ref(), &command.call_id, command.user_id)
                .await?;
        let outcome = self
            .participants
            .disconnect(&channel_id, command.user_id, self.clock.now())
            .await?;
        let participant = outcome
            .participant
            .ok_or(UseCaseError::CallParticipantNotConnected)?;
        if outcome.connected_remaining == 0 {
            match self
                .end_call
                .execute(EndCallCommand {
                    id: channel_id,
                    ended_by: command.user_id,
                })
                .await
            {
                Ok(_) | Err(UseCaseError::CallAlreadyTerminal { .. }) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(participant)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::{TimeZone, Utc};
    use kudicall_common::{CallId, TestClock, UserId};
    use kudicall_domain::calls::{Call, CallStatus, CallType, DispatchKind};

    use super::*;
    use crate::calls::testing::{dependencies, FakeBulkDispatchSignalRegistry};

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).single().unwrap()
    }

    #[tokio::test]
    async fn last_participant_leaving_ends_an_accepted_call() {
        let caller = UserId::generate();
        let callee = UserId::generate();
        let mut call = Call::new(
            CallId::generate(),
            caller,
            DispatchKind::Direct {
                callee_user_id: callee,
            },
            CallType::Audio,
            "channel-1".to_string(),
            now(),
        );
        call.accept(now()).unwrap();
        let clock = Arc::new(TestClock::new(now()));
        let (deps, state) = dependencies(clock.clone());
        deps.calls.create(&call).await.unwrap();
        deps.call_participants
            .connect(
                kudicall_common::CallParticipantId::generate(),
                &call.channel_id,
                caller,
                now(),
            )
            .await
            .unwrap();
        let end_call = Arc::new(EndCall::new(
            deps.calls.clone(),
            Arc::new(FakeBulkDispatchSignalRegistry::default()),
            deps.realtime,
            clock.clone(),
        ));
        let use_case = LeaveCall::new(deps.calls, deps.call_participants, end_call, clock);

        use_case
            .execute(LeaveCallCommand {
                call_id: call.channel_id,
                user_id: caller,
            })
            .await
            .unwrap();

        assert_eq!(state.calls.lock().unwrap()[0].status, CallStatus::Ended);
    }
}

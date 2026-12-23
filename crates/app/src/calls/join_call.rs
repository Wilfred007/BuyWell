//! [`JoinCall`]: connect an authenticated call participant to live presence.

use std::sync::Arc;

use kudicall_common::{CallParticipantId, Clock, UserId};
use kudicall_domain::calls::port::{CallParticipantRepository, CallRepository};
use kudicall_domain::calls::CallParticipant;

use super::participant_access::{ensure_channel_is_live, resolve_authorized_channel};
use crate::error::UseCaseError;

/// Request to mark one authenticated user connected to a call.
pub struct JoinCallCommand {
    /// Call UUID or signaling channel identifier.
    pub call_id: String,
    /// Authenticated participant.
    pub user_id: UserId,
}

/// Connects or reconnects a participant to a live call channel.
pub struct JoinCall {
    calls: Arc<dyn CallRepository>,
    participants: Arc<dyn CallParticipantRepository>,
    clock: Arc<dyn Clock>,
}

impl JoinCall {
    /// Build the use case.
    pub fn new(
        calls: Arc<dyn CallRepository>,
        participants: Arc<dyn CallParticipantRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            calls,
            participants,
            clock,
        }
    }

    /// Connect the actor and return the channel's connected participants.
    ///
    /// # Transaction boundary
    ///
    /// Call authorization is read first. The participant adapter then performs
    /// its reconnect upsert atomically. Listing is a separate read; presence is
    /// deliberately live state and may change immediately after the response.
    pub async fn execute(
        &self,
        command: JoinCallCommand,
    ) -> Result<Vec<CallParticipant>, UseCaseError> {
        let (channel_id, calls) =
            resolve_authorized_channel(self.calls.as_ref(), &command.call_id, command.user_id)
                .await?;
        ensure_channel_is_live(&calls)?;
        self.participants
            .connect(
                CallParticipantId::generate(),
                &channel_id,
                command.user_id,
                self.clock.now(),
            )
            .await?;
        Ok(self.participants.list_connected(&channel_id).await?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::{TimeZone, Utc};
    use kudicall_common::{CallId, TestClock, UserId};
    use kudicall_domain::calls::{Call, CallType, DispatchKind};

    use super::*;
    use crate::calls::testing::dependencies;

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).single().unwrap()
    }

    #[tokio::test]
    async fn reconnect_keeps_one_connected_presence() {
        let caller = UserId::generate();
        let call = Call::new(
            CallId::generate(),
            caller,
            DispatchKind::Direct {
                callee_user_id: UserId::generate(),
            },
            CallType::Audio,
            "channel-1".to_string(),
            now(),
        );
        let clock = Arc::new(TestClock::new(now()));
        let (deps, state) = dependencies(clock.clone());
        deps.calls.create(&call).await.unwrap();
        let use_case = JoinCall::new(deps.calls, deps.call_participants, clock);

        use_case
            .execute(JoinCallCommand {
                call_id: call.id.to_string(),
                user_id: caller,
            })
            .await
            .unwrap();
        let result = use_case
            .execute(JoinCallCommand {
                call_id: call.channel_id,
                user_id: caller,
            })
            .await
            .unwrap();

        assert_eq!(result.len(), 1);
        assert_eq!(state.call_participants.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn unrelated_user_cannot_join() {
        let call = Call::new(
            CallId::generate(),
            UserId::generate(),
            DispatchKind::Direct {
                callee_user_id: UserId::generate(),
            },
            CallType::Audio,
            "channel-1".to_string(),
            now(),
        );
        let clock = Arc::new(TestClock::new(now()));
        let (deps, state) = dependencies(clock.clone());
        deps.calls.create(&call).await.unwrap();
        let use_case = JoinCall::new(deps.calls, deps.call_participants, clock);

        let error = use_case
            .execute(JoinCallCommand {
                call_id: call.channel_id,
                user_id: UserId::generate(),
            })
            .await
            .unwrap_err();

        assert!(matches!(error, UseCaseError::NotACallParticipant));
        assert!(state.call_participants.lock().unwrap().is_empty());
    }
}

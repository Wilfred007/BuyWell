//! [`ConnectQueuedCall`]: connect the next caller waiting for a store.

use std::sync::Arc;

use kudicall_common::{Clock, StoreId, UserId};
use kudicall_domain::calls::port::{
    BeginQueueConnectionOutcome, CallQueueRepository, MarkQueueConnectedOutcome,
};
use kudicall_domain::calls::CallQueueEntry;

use crate::error::UseCaseError;

/// Recipient and signaling assignment for a store's next waiting caller.
pub struct ConnectQueuedCallCommand {
    /// Store whose first active queue entry is selected.
    pub store_id: StoreId,
    /// Available recipient assigned to the call.
    pub callee_id: UserId,
    /// Signaling channel assigned to the call.
    pub channel_id: String,
}

/// Result of attempting to connect a store's active queue head.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConnectQueuedCallOutcome {
    /// No unexpired queued caller currently waits for the store.
    NoQueuedCall,
    /// The queue head completed both connection state transitions.
    Connected {
        /// Persisted connected entry.
        entry: CallQueueEntry,
    },
}

/// Moves the first unexpired queue entry from queued to connected.
pub struct ConnectQueuedCall {
    queue: Arc<dyn CallQueueRepository>,
    clock: Arc<dyn Clock>,
}

impl ConnectQueuedCall {
    /// Build the queue-connection orchestrator.
    pub fn new(queue: Arc<dyn CallQueueRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { queue, clock }
    }

    /// Assign the queue head, then record its accepted connection.
    ///
    /// Each transition is atomic in the repository. A concurrent resolver
    /// between the selection and either guarded write is reported explicitly.
    pub async fn execute(
        &self,
        cmd: ConnectQueuedCallCommand,
    ) -> Result<ConnectQueuedCallOutcome, UseCaseError> {
        let now = self.clock.now();
        let Some(next) = self.queue.get_next_queued_call(cmd.store_id, now).await? else {
            return Ok(ConnectQueuedCallOutcome::NoQueuedCall);
        };
        let queue_id = next.id;
        match self
            .queue
            .connect_queued_call(queue_id, cmd.callee_id, &cmd.channel_id, now)
            .await?
        {
            BeginQueueConnectionOutcome::Connecting { .. } => {}
            BeginQueueConnectionOutcome::Expired { .. } => {
                return Err(UseCaseError::CallQueueEntryExpired { queue_id });
            }
            BeginQueueConnectionOutcome::AlreadyResolved { status } => {
                return Err(UseCaseError::CallQueueEntryAlreadyResolved { status });
            }
            BeginQueueConnectionOutcome::NotFound => {
                return Err(UseCaseError::CallQueueEntryNotFound);
            }
        }
        match self.queue.mark_queued_call_connected(queue_id, now).await? {
            MarkQueueConnectedOutcome::Connected { entry }
            | MarkQueueConnectedOutcome::AlreadyConnected { entry } => {
                Ok(ConnectQueuedCallOutcome::Connected { entry })
            }
            MarkQueueConnectedOutcome::AlreadyResolved { status } => {
                Err(UseCaseError::CallQueueEntryAlreadyResolved { status })
            }
            MarkQueueConnectedOutcome::NotFound => Err(UseCaseError::CallQueueEntryNotFound),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;
    use std::sync::Arc;

    use chrono::{Duration, TimeZone, Utc};
    use kudicall_common::{Clock, StoreId, TestClock, UserId};
    use kudicall_domain::calls::{
        CallIntentType, CallQueueEntry, CallQueueRequest, CallQueueStatus, FrequencyType,
        UrgencyLevel,
    };
    use uuid::Uuid;

    use super::{ConnectQueuedCall, ConnectQueuedCallCommand, ConnectQueuedCallOutcome};
    use crate::calls::testing::dependencies;

    fn clock() -> Arc<TestClock> {
        Arc::new(TestClock::new(
            Utc.timestamp_opt(1_700_000_000, 0).single().unwrap(),
        ))
    }

    fn entry(store_id: StoreId, caller_id: UserId, now: chrono::DateTime<Utc>) -> CallQueueEntry {
        CallQueueEntry::new(
            Uuid::new_v4(),
            store_id,
            caller_id,
            CallQueueRequest {
                intent_type: CallIntentType::ReadyToBuy,
                request_description: "I need this product today".to_string(),
                urgency_level: UrgencyLevel::VeryUrgent,
                is_one_time: true,
                location_type: None,
                frequency_type: FrequencyType::Once,
            },
            NonZeroU32::MIN,
            now + Duration::minutes(2),
            now,
        )
    }

    #[tokio::test]
    async fn the_next_waiting_caller_moves_through_connecting_to_connected() {
        let test_clock = clock();
        let now = test_clock.now();
        let store_id = StoreId::generate();
        let caller_id = UserId::generate();
        let callee_id = UserId::generate();
        let queued = entry(store_id, caller_id, now);
        let (deps, state) = dependencies(test_clock);
        state
            .call_queue_entries
            .lock()
            .unwrap()
            .push(queued.clone());
        let use_case = ConnectQueuedCall::new(deps.call_queue, deps.clock);

        let outcome = use_case
            .execute(ConnectQueuedCallCommand {
                store_id,
                callee_id,
                channel_id: "channel-queued-1".to_string(),
            })
            .await
            .unwrap();

        let ConnectQueuedCallOutcome::Connected { entry } = outcome else {
            panic!("a waiting caller should connect");
        };
        assert_eq!(entry.id, queued.id);
        assert_eq!(entry.status, CallQueueStatus::Connected);
        assert_eq!(entry.callee_id, Some(callee_id));
        assert_eq!(entry.channel_id.as_deref(), Some("channel-queued-1"));
        assert_eq!(entry.connected_at, Some(now));
    }
}

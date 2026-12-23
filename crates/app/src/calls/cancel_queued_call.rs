//! [`CancelQueuedCall`]: atomically cancel a caller-owned queue entry.

use std::sync::Arc;

use kudicall_common::{Clock, UserId};
use kudicall_domain::calls::port::{CallQueueRepository, CancelQueuedCallOutcome};
use kudicall_domain::calls::CallQueueEntry;
use uuid::Uuid;

use crate::error::UseCaseError;

/// Caller-scoped queue cancellation request.
pub struct CancelQueuedCallCommand {
    /// Queue entry to cancel.
    pub queue_id: Uuid,
    /// Authenticated caller who owns the entry.
    pub caller_id: UserId,
}

/// Cancels one still-queued caller through the repository's atomic operation.
pub struct CancelQueuedCall {
    queue: Arc<dyn CallQueueRepository>,
    clock: Arc<dyn Clock>,
}

impl CancelQueuedCall {
    /// Build the queue-cancellation use case.
    pub fn new(queue: Arc<dyn CallQueueRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { queue, clock }
    }

    /// Cancel the caller-owned entry and return its persisted terminal state.
    pub async fn execute(
        &self,
        cmd: CancelQueuedCallCommand,
    ) -> Result<CallQueueEntry, UseCaseError> {
        match self
            .queue
            .cancel_queued_call(cmd.queue_id, cmd.caller_id, self.clock.now())
            .await?
        {
            CancelQueuedCallOutcome::Cancelled { entry } => Ok(entry),
            CancelQueuedCallOutcome::NotAuthorized => {
                Err(UseCaseError::CallQueueEntryNotAuthorized)
            }
            CancelQueuedCallOutcome::AlreadyResolved { status } => {
                Err(UseCaseError::CallQueueEntryAlreadyResolved { status })
            }
            CancelQueuedCallOutcome::NotFound => Err(UseCaseError::CallQueueEntryNotFound),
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

    use super::{CancelQueuedCall, CancelQueuedCallCommand};
    use crate::calls::testing::dependencies;

    fn clock() -> Arc<TestClock> {
        Arc::new(TestClock::new(
            Utc.timestamp_opt(1_700_000_000, 0).single().unwrap(),
        ))
    }

    fn entry(
        store_id: StoreId,
        caller_id: UserId,
        position: u32,
        now: chrono::DateTime<Utc>,
    ) -> CallQueueEntry {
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
            NonZeroU32::new(position).unwrap(),
            now + Duration::minutes(2),
            now,
        )
    }

    #[tokio::test]
    async fn cancelling_a_caller_owned_entry_closes_the_position_gap_atomically() {
        let test_clock = clock();
        let now = test_clock.now();
        let store_id = StoreId::generate();
        let callers = [UserId::generate(), UserId::generate(), UserId::generate()];
        let entries = [
            entry(store_id, callers[0], 1, now),
            entry(store_id, callers[1], 2, now),
            entry(store_id, callers[2], 3, now),
        ];
        let cancelled_id = entries[1].id;
        let (deps, state) = dependencies(test_clock);
        state.call_queue_entries.lock().unwrap().extend(entries);
        let use_case = CancelQueuedCall::new(deps.call_queue, deps.clock);

        let cancelled = use_case
            .execute(CancelQueuedCallCommand {
                queue_id: cancelled_id,
                caller_id: callers[1],
            })
            .await
            .unwrap();

        assert_eq!(cancelled.status, CallQueueStatus::Cancelled);
        let active_positions = state
            .call_queue_entries
            .lock()
            .unwrap()
            .iter()
            .filter(|entry| entry.status == CallQueueStatus::Queued)
            .map(|entry| entry.position.get())
            .collect::<Vec<_>>();
        assert_eq!(active_positions, [1, 2]);
    }
}

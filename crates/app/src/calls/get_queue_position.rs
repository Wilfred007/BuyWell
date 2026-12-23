//! [`GetQueuePosition`]: read a caller's active place in a store queue.

use std::sync::Arc;

use kudicall_domain::calls::port::{CallQueueRepository, QueuePosition};
use uuid::Uuid;

use crate::error::UseCaseError;

/// Read request for one queue entry's current active position.
pub struct GetQueuePositionQuery {
    /// Queue entry whose current position is requested.
    pub queue_id: Uuid,
}

/// Reads a queue entry and its store's active length consistently.
pub struct GetQueuePosition {
    queue: Arc<dyn CallQueueRepository>,
}

impl GetQueuePosition {
    /// Build the queue-position query.
    pub fn new(queue: Arc<dyn CallQueueRepository>) -> Self {
        Self { queue }
    }

    /// Return `None` when the entry is missing or no longer queued.
    pub async fn execute(
        &self,
        query: GetQueuePositionQuery,
    ) -> Result<Option<QueuePosition>, UseCaseError> {
        Ok(self.queue.get_queue_position(query.queue_id).await?)
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;
    use std::sync::Arc;

    use chrono::{Duration, TimeZone, Utc};
    use kudicall_common::{Clock, StoreId, TestClock, UserId};
    use kudicall_domain::calls::port::QueuePosition;
    use kudicall_domain::calls::{
        CallIntentType, CallQueueEntry, CallQueueRequest, FrequencyType, UrgencyLevel,
    };
    use uuid::Uuid;

    use super::{GetQueuePosition, GetQueuePositionQuery};
    use crate::calls::testing::dependencies;

    fn clock() -> Arc<TestClock> {
        Arc::new(TestClock::new(
            Utc.timestamp_opt(1_700_000_000, 0).single().unwrap(),
        ))
    }

    fn entry(store_id: StoreId, position: u32, now: chrono::DateTime<Utc>) -> CallQueueEntry {
        CallQueueEntry::new(
            Uuid::new_v4(),
            store_id,
            UserId::generate(),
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
    async fn a_waiting_caller_sees_position_and_active_queue_length_together() {
        let test_clock = clock();
        let store_id = StoreId::generate();
        let entries = [
            entry(store_id, 1, test_clock.now()),
            entry(store_id, 2, test_clock.now()),
        ];
        let queue_id = entries[1].id;
        let (deps, state) = dependencies(test_clock);
        state.call_queue_entries.lock().unwrap().extend(entries);
        let use_case = GetQueuePosition::new(deps.call_queue);

        let position = use_case
            .execute(GetQueuePositionQuery { queue_id })
            .await
            .unwrap();

        assert_eq!(
            position,
            Some(QueuePosition {
                position: NonZeroU32::new(2).unwrap(),
                total_in_queue: NonZeroU32::new(2).unwrap(),
            })
        );
    }
}

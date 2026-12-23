//! The [`CallQueueEntry`] aggregate for store calls waiting on busy recipients.

use std::num::NonZeroU32;

use chrono::{DateTime, Utc};
use kudicall_common::{StoreId, UserId};
use uuid::Uuid;

use crate::calls::value_object::{
    CallIntentType, CallQueueStatus, FrequencyType, LocationType, UrgencyLevel,
};

/// The confirmed request details retained while a caller waits in a store queue.
///
/// This is the subset of B1's questionnaire persisted by legacy's
/// `call_queue` table. It composes the existing field value objects rather
/// than introducing competing intent, urgency, location, or frequency types.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallQueueRequest {
    /// Why the caller wants to reach the store.
    pub intent_type: CallIntentType,
    /// The caller's free-text description of what they need.
    pub request_description: String,
    /// How soon the caller needs a response.
    pub urgency_level: UrgencyLevel,
    /// Whether this is a one-time need.
    pub is_one_time: bool,
    /// Where the caller needs the product or service, when specified.
    pub location_type: Option<LocationType>,
    /// How often the caller needs the product or service.
    pub frequency_type: FrequencyType,
}

/// A store call waiting for one of the store's recipients to become available.
///
/// `position` is non-zero by construction. Contiguity across all queued
/// entries for a store is maintained by [`recalculate_queue_positions`] and
/// is also part of the atomic [`crate::calls::port::CallQueueRepository`]
/// adapter contract.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallQueueEntry {
    /// This queue entry's legacy UUID identifier.
    pub id: Uuid,
    /// The store whose recipients are currently busy.
    pub store_id: StoreId,
    /// The user waiting to place the call.
    pub caller_id: UserId,
    /// The recipient selected when connection begins.
    pub callee_id: Option<UserId>,
    /// The caller's confirmed request snapshot.
    pub request: CallQueueRequest,
    /// This entry's one-based place among the store's queued entries.
    pub position: NonZeroU32,
    /// The signaling channel assigned when connection begins.
    pub channel_id: Option<String>,
    /// This entry's queue lifecycle state.
    pub status: CallQueueStatus,
    /// When the entry joined the queue.
    pub created_at: DateTime<Utc>,
    /// The deadline after which a still-queued entry expires.
    pub expires_at: DateTime<Utc>,
    /// When the selected recipient accepted, if connected.
    pub connected_at: Option<DateTime<Utc>>,
    /// When queue state or position last changed.
    pub updated_at: DateTime<Utc>,
}

impl CallQueueEntry {
    /// Build an entry in `Queued` with no recipient or signaling channel yet.
    pub fn new(
        id: Uuid,
        store_id: StoreId,
        caller_id: UserId,
        request: CallQueueRequest,
        position: NonZeroU32,
        expires_at: DateTime<Utc>,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            store_id,
            caller_id,
            callee_id: None,
            request,
            position,
            channel_id: None,
            status: CallQueueStatus::Queued,
            created_at: now,
            expires_at,
            connected_at: None,
            updated_at: now,
        }
    }
}

/// Restore contiguous one-based positions for a store's active queue.
///
/// Entries must be supplied in their desired queue order (normally
/// `created_at`, then the prior position). Terminal and connecting entries,
/// and entries belonging to another store, retain their historical position.
pub fn recalculate_queue_positions(
    entries: &mut [CallQueueEntry],
    store_id: StoreId,
    now: DateTime<Utc>,
) {
    let mut next_position = NonZeroU32::MIN;
    for entry in entries
        .iter_mut()
        .filter(|entry| entry.store_id == store_id && entry.status == CallQueueStatus::Queued)
    {
        if entry.position != next_position {
            entry.position = next_position;
            entry.updated_at = now;
        }
        next_position = next_position.saturating_add(1);
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use chrono::{Duration, TimeZone, Utc};
    use kudicall_common::{StoreId, UserId};
    use uuid::Uuid;

    use super::{recalculate_queue_positions, CallQueueEntry, CallQueueRequest};
    use crate::calls::value_object::{
        CallIntentType, CallQueueStatus, FrequencyType, LocationType, UrgencyLevel,
    };

    fn now() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0)
            .single()
            .expect("fixed timestamp must be valid")
    }

    fn entry(position: u32) -> CallQueueEntry {
        CallQueueEntry::new(
            Uuid::new_v4(),
            StoreId::generate(),
            UserId::generate(),
            CallQueueRequest {
                intent_type: CallIntentType::ReadyToBuy,
                request_description: "I need this product delivered today".to_string(),
                urgency_level: UrgencyLevel::VeryUrgent,
                is_one_time: true,
                location_type: Some(LocationType::Home),
                frequency_type: FrequencyType::Once,
            },
            NonZeroU32::new(position).expect("test positions are non-zero"),
            now() + Duration::seconds(120),
            now(),
        )
    }

    #[test]
    fn a_new_entry_is_queued_at_a_one_based_position_until_its_deadline() {
        let entry = entry(1);

        assert_eq!(entry.status, CallQueueStatus::Queued);
        assert_eq!(entry.position.get(), 1);
        assert_eq!(entry.expires_at, now() + Duration::seconds(120));
        assert_eq!(entry.callee_id, None);
        assert_eq!(entry.channel_id, None);
    }

    #[test]
    fn cancelling_position_two_of_four_closes_the_gap() {
        let store_id = StoreId::generate();
        let mut entries = (1..=4).map(entry).collect::<Vec<_>>();
        for queued in &mut entries {
            queued.store_id = store_id;
        }
        entries[1].status = CallQueueStatus::Cancelled;

        recalculate_queue_positions(&mut entries, store_id, now());

        let queued_positions = entries
            .iter()
            .filter(|entry| entry.status == CallQueueStatus::Queued)
            .map(|entry| entry.position.get())
            .collect::<Vec<_>>();
        assert_eq!(queued_positions, [1, 2, 3]);
        assert_eq!(entries[1].position.get(), 2);
    }

    proptest::proptest! {
        #[test]
        fn recalculation_never_leaves_gaps_or_duplicates(
            queue_size in 1_u32..100,
            cancelled_position in 1_u32..100,
        ) {
            let store_id = StoreId::generate();
            let mut entries = (1..=queue_size).map(entry).collect::<Vec<_>>();
            for queued in &mut entries {
                queued.store_id = store_id;
            }
            let cancelled_index = (cancelled_position % queue_size) as usize;
            entries[cancelled_index].status = CallQueueStatus::Cancelled;

            recalculate_queue_positions(&mut entries, store_id, now());

            let positions = entries
                .iter()
                .filter(|entry| entry.status == CallQueueStatus::Queued)
                .map(|entry| entry.position.get())
                .collect::<Vec<_>>();
            let expected = (1..queue_size).collect::<Vec<_>>();
            proptest::prop_assert_eq!(positions, expected);
        }
    }
}

//! The [`CallQueueRepository`] port for atomic store call-waiting operations.

use std::num::NonZeroU32;

use chrono::{DateTime, Utc};
use kudicall_common::{StoreId, UserId};
use uuid::Uuid;

use crate::calls::{CallQueueEntry, CallQueueRequest, CallQueueStatus};
use crate::error::DomainError;

/// Inputs required for one capacity-checked enqueue operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AddToQueueRequest {
    /// The store whose recipients are busy.
    pub store_id: StoreId,
    /// The caller joining the queue.
    pub caller_id: UserId,
    /// The caller's confirmed request snapshot.
    pub request: CallQueueRequest,
    /// The capacity read from the store's call settings.
    pub max_queue_size: u32,
    /// The deadline derived from the configured queue timeout.
    pub expires_at: DateTime<Utc>,
    /// The injected time at which the enqueue is attempted.
    pub now: DateTime<Utc>,
}

/// Result of atomically adding a caller to a capacity-limited store queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddToQueueOutcome {
    /// The entry was assigned the next contiguous one-based position.
    Added {
        /// The persisted entry, including its assigned identifier and position.
        entry: CallQueueEntry,
    },
    /// The number of queued entries already meets the configured capacity.
    Full,
}

/// Result of atomically assigning a recipient and channel to a queued call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BeginQueueConnectionOutcome {
    /// The entry moved from `Queued` to `Connecting`.
    Connecting {
        /// The persisted entry with its recipient and channel assigned.
        entry: CallQueueEntry,
    },
    /// The queue deadline elapsed before the connection could begin.
    Expired {
        /// The entry after it was marked expired.
        entry: CallQueueEntry,
    },
    /// The entry exists but is no longer queued.
    AlreadyResolved {
        /// The lifecycle state that prevented connection.
        status: CallQueueStatus,
    },
    /// No queue entry has the supplied identifier.
    NotFound,
}

/// Result of atomically recording that a connecting queue entry was accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MarkQueueConnectedOutcome {
    /// The entry moved from `Connecting` to `Connected`.
    Connected {
        /// The persisted connected entry.
        entry: CallQueueEntry,
    },
    /// An earlier request already completed this transition.
    AlreadyConnected {
        /// The previously connected entry.
        entry: CallQueueEntry,
    },
    /// The entry exists but is not connecting or connected.
    AlreadyResolved {
        /// The lifecycle state that prevented connection completion.
        status: CallQueueStatus,
    },
    /// No queue entry has the supplied identifier.
    NotFound,
}

/// Result of atomically cancelling a caller's still-queued entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CancelQueuedCallOutcome {
    /// Cancellation succeeded and the remaining active queue was reindexed.
    Cancelled {
        /// The persisted cancelled entry.
        entry: CallQueueEntry,
    },
    /// The entry belongs to a different caller.
    NotAuthorized,
    /// The entry exists but is no longer queued.
    AlreadyResolved {
        /// The lifecycle state that prevented cancellation.
        status: CallQueueStatus,
    },
    /// No queue entry has the supplied identifier.
    NotFound,
}

/// A caller's current place and the active queue length observed together.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueuePosition {
    /// The caller's one-based place in the queue.
    pub position: NonZeroU32,
    /// The total number of entries currently queued for the store.
    pub total_in_queue: NonZeroU32,
}

/// Atomic persistence operations for store call waiting.
///
/// Adapters must serialize position-changing writes per store. Enqueue assigns
/// `COUNT(queued) + 1` and enforces `max_queue_size` in the same transaction.
/// Cancellation and expiry mark entries terminal and restore contiguous
/// positions for every remaining `Queued` entry before committing. Connection
/// writes use conditional status guards so competing workers cannot assign the
/// same entry twice.
#[async_trait::async_trait]
pub trait CallQueueRepository: Send + Sync {
    /// Report whether every requested recipient is on a ringing or accepted call.
    ///
    /// An empty recipient set returns `false`; a store with no resolved
    /// recipients is not treated as a busy store eligible for call waiting.
    async fn are_all_recipients_busy(
        &self,
        recipient_user_ids: &[UserId],
    ) -> Result<bool, DomainError>;

    /// Add a caller if capacity remains, assigning the next one-based position.
    async fn add_to_queue(
        &self,
        request: &AddToQueueRequest,
    ) -> Result<AddToQueueOutcome, DomainError>;

    /// Return the first unexpired queued entry in position order.
    async fn get_next_queued_call(
        &self,
        store_id: StoreId,
        now: DateTime<Utc>,
    ) -> Result<Option<CallQueueEntry>, DomainError>;

    /// Assign a recipient and channel if the entry is still queued and unexpired.
    async fn connect_queued_call(
        &self,
        queue_id: Uuid,
        callee_id: UserId,
        channel_id: &str,
        now: DateTime<Utc>,
    ) -> Result<BeginQueueConnectionOutcome, DomainError>;

    /// Mark a connecting entry connected and record its acceptance time.
    async fn mark_queued_call_connected(
        &self,
        queue_id: Uuid,
        now: DateTime<Utc>,
    ) -> Result<MarkQueueConnectedOutcome, DomainError>;

    /// Cancel a caller-owned queued entry and reindex its store before commit.
    async fn cancel_queued_call(
        &self,
        queue_id: Uuid,
        caller_id: UserId,
        now: DateTime<Utc>,
    ) -> Result<CancelQueuedCallOutcome, DomainError>;

    /// Read a still-queued entry's position and queue length consistently.
    async fn get_queue_position(
        &self,
        queue_id: Uuid,
    ) -> Result<Option<QueuePosition>, DomainError>;

    /// Expire every due queued entry and reindex each affected store atomically.
    async fn cleanup_expired_entries(&self, now: DateTime<Utc>) -> Result<u64, DomainError>;
}

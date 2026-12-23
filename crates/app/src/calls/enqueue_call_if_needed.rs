//! [`EnqueueCallIfNeeded`]: queue a store call only when every recipient is busy.

use std::sync::Arc;

use kudicall_common::{Clock, StoreId, UserId};
use kudicall_domain::calls::port::{
    AddToQueueOutcome, AddToQueueRequest, CallQueueRepository, StoreCallSettingsProvider,
};
use kudicall_domain::calls::{CallQueueEntry, CallQueueRequest};

use crate::error::UseCaseError;

/// Inputs needed to decide whether a store call should wait.
pub struct EnqueueCallIfNeededCommand {
    /// Store whose resolved recipients would receive the call.
    pub store_id: StoreId,
    /// User placing the call.
    pub caller_id: UserId,
    /// Resolved store recipients checked for active calls.
    pub recipient_user_ids: Vec<UserId>,
    /// Confirmed request retained while the caller waits.
    pub request: CallQueueRequest,
}

/// Result of checking the call-waiting gate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnqueueCallIfNeededOutcome {
    /// At least one recipient is available, so normal call initiation continues.
    NoQueueNeeded,
    /// The caller was added within the store's configured capacity.
    Queued {
        /// Persisted entry with its assigned id and one-based position.
        entry: CallQueueEntry,
    },
}

/// Queues a store call only when all resolved recipients are busy.
pub struct EnqueueCallIfNeeded {
    queue: Arc<dyn CallQueueRepository>,
    settings: Arc<dyn StoreCallSettingsProvider>,
    clock: Arc<dyn Clock>,
}

impl EnqueueCallIfNeeded {
    /// Build the busy-recipient and call-waiting gate.
    pub fn new(
        queue: Arc<dyn CallQueueRepository>,
        settings: Arc<dyn StoreCallSettingsProvider>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            queue,
            settings,
            clock,
        }
    }

    /// Return without queueing when at least one recipient is available.
    pub async fn execute(
        &self,
        cmd: EnqueueCallIfNeededCommand,
    ) -> Result<EnqueueCallIfNeededOutcome, UseCaseError> {
        if !self
            .queue
            .are_all_recipients_busy(&cmd.recipient_user_ids)
            .await?
        {
            return Ok(EnqueueCallIfNeededOutcome::NoQueueNeeded);
        }
        let settings = self
            .settings
            .get_for_store(cmd.store_id)
            .await?
            .ok_or(UseCaseError::StoreCallSettingsNotFound)?;
        if !settings.call_waiting_enabled {
            return Err(UseCaseError::CallWaitingDisabled);
        }
        if !settings.queue_enabled {
            return Err(UseCaseError::CallQueueDisabled);
        }
        let now = self.clock.now();
        let request = AddToQueueRequest {
            store_id: cmd.store_id,
            caller_id: cmd.caller_id,
            request: cmd.request,
            max_queue_size: settings.max_queue_size,
            expires_at: now + chrono::Duration::seconds(i64::from(settings.queue_timeout_seconds)),
            now,
        };
        match self.queue.add_to_queue(&request).await? {
            AddToQueueOutcome::Added { entry } => Ok(EnqueueCallIfNeededOutcome::Queued { entry }),
            AddToQueueOutcome::Full => Err(UseCaseError::CallQueueFull),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use chrono::{TimeZone, Utc};
    use kudicall_common::{Clock, StoreId, TestClock, UserId};
    use kudicall_domain::calls::port::StoreCallSettings;
    use kudicall_domain::calls::{
        CallIntentType, CallQueueRequest, FrequencyType, LocationType, UrgencyLevel,
    };

    use super::{EnqueueCallIfNeeded, EnqueueCallIfNeededCommand, EnqueueCallIfNeededOutcome};
    use crate::calls::testing::dependencies;

    fn clock() -> Arc<TestClock> {
        Arc::new(TestClock::new(
            Utc.timestamp_opt(1_700_000_000, 0).single().unwrap(),
        ))
    }

    fn request() -> CallQueueRequest {
        CallQueueRequest {
            intent_type: CallIntentType::ReadyToBuy,
            request_description: "I need this product today".to_string(),
            urgency_level: UrgencyLevel::VeryUrgent,
            is_one_time: true,
            location_type: Some(LocationType::Home),
            frequency_type: FrequencyType::Once,
        }
    }

    #[tokio::test]
    async fn an_available_recipient_does_not_require_a_queue() {
        let (deps, state) = dependencies(clock());
        let use_case =
            EnqueueCallIfNeeded::new(deps.call_queue, deps.store_call_settings, deps.clock);

        let outcome = use_case
            .execute(EnqueueCallIfNeededCommand {
                store_id: StoreId::generate(),
                caller_id: UserId::generate(),
                recipient_user_ids: vec![UserId::generate()],
                request: request(),
            })
            .await
            .unwrap();

        assert_eq!(outcome, EnqueueCallIfNeededOutcome::NoQueueNeeded);
        assert!(state.call_queue_entries.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_busy_store_with_queueing_enabled_adds_the_caller() {
        let store_id = StoreId::generate();
        let caller_id = UserId::generate();
        let recipients = vec![UserId::generate(), UserId::generate()];
        let test_clock = clock();
        let expected_expiry = test_clock.now() + chrono::Duration::seconds(90);
        let (deps, state) = dependencies(test_clock);
        state
            .busy_recipients
            .lock()
            .unwrap()
            .extend(recipients.iter().copied());
        state.store_call_settings.lock().unwrap().insert(
            store_id,
            StoreCallSettings {
                call_waiting_enabled: true,
                queue_enabled: true,
                max_queue_size: 3,
                queue_timeout_seconds: 90,
            },
        );
        let use_case =
            EnqueueCallIfNeeded::new(deps.call_queue, deps.store_call_settings, deps.clock);

        let outcome = use_case
            .execute(EnqueueCallIfNeededCommand {
                store_id,
                caller_id,
                recipient_user_ids: recipients,
                request: request(),
            })
            .await
            .unwrap();

        let EnqueueCallIfNeededOutcome::Queued { entry } = outcome else {
            panic!("busy enabled store should queue the caller");
        };
        assert_eq!(entry.store_id, store_id);
        assert_eq!(entry.caller_id, caller_id);
        assert_eq!(entry.position.get(), 1);
        assert_eq!(entry.expires_at, expected_expiry);
    }

    #[tokio::test]
    async fn a_busy_store_with_call_waiting_disabled_is_refused() {
        let store_id = StoreId::generate();
        let recipient_id = UserId::generate();
        let (deps, state) = dependencies(clock());
        state.busy_recipients.lock().unwrap().insert(recipient_id);
        state.store_call_settings.lock().unwrap().insert(
            store_id,
            StoreCallSettings {
                call_waiting_enabled: false,
                queue_enabled: true,
                max_queue_size: 3,
                queue_timeout_seconds: 90,
            },
        );
        let use_case =
            EnqueueCallIfNeeded::new(deps.call_queue, deps.store_call_settings, deps.clock);

        let error = use_case
            .execute(EnqueueCallIfNeededCommand {
                store_id,
                caller_id: UserId::generate(),
                recipient_user_ids: vec![recipient_id],
                request: request(),
            })
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            crate::error::UseCaseError::CallWaitingDisabled
        ));
        assert!(state.call_queue_entries.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_busy_store_with_queueing_disabled_is_refused() {
        let store_id = StoreId::generate();
        let recipient_id = UserId::generate();
        let (deps, state) = dependencies(clock());
        state.busy_recipients.lock().unwrap().insert(recipient_id);
        state.store_call_settings.lock().unwrap().insert(
            store_id,
            StoreCallSettings {
                call_waiting_enabled: true,
                queue_enabled: false,
                max_queue_size: 3,
                queue_timeout_seconds: 90,
            },
        );
        let use_case =
            EnqueueCallIfNeeded::new(deps.call_queue, deps.store_call_settings, deps.clock);

        let error = use_case
            .execute(EnqueueCallIfNeededCommand {
                store_id,
                caller_id: UserId::generate(),
                recipient_user_ids: vec![recipient_id],
                request: request(),
            })
            .await
            .unwrap_err();

        assert!(matches!(
            error,
            crate::error::UseCaseError::CallQueueDisabled
        ));
        assert!(state.call_queue_entries.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn capacity_is_enforced_atomically_by_the_queue_repository() {
        let store_id = StoreId::generate();
        let recipient_id = UserId::generate();
        let (deps, state) = dependencies(clock());
        state.busy_recipients.lock().unwrap().insert(recipient_id);
        state.store_call_settings.lock().unwrap().insert(
            store_id,
            StoreCallSettings {
                call_waiting_enabled: true,
                queue_enabled: true,
                max_queue_size: 1,
                queue_timeout_seconds: 90,
            },
        );
        let use_case =
            EnqueueCallIfNeeded::new(deps.call_queue, deps.store_call_settings, deps.clock);
        let command = |caller_id| EnqueueCallIfNeededCommand {
            store_id,
            caller_id,
            recipient_user_ids: vec![recipient_id],
            request: request(),
        };
        use_case.execute(command(UserId::generate())).await.unwrap();

        let error = use_case
            .execute(command(UserId::generate()))
            .await
            .unwrap_err();

        assert!(matches!(error, crate::error::UseCaseError::CallQueueFull));
        assert_eq!(state.call_queue_entries.lock().unwrap().len(), 1);
    }
}

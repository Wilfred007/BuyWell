//! In-memory fakes implementing the privacy ports, for use-case unit tests.

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::UserId;
use kudicall_domain::error::DomainError;
use kudicall_domain::presence::PresenceChangeNotifier;
use kudicall_domain::privacy::{
    BlockRepository, PresenceSettings, PresenceSettingsRepository, UserBlock,
};

/// The shared in-memory database the fakes read and write.
#[derive(Default)]
pub struct Store {
    /// Stored blocks, in insertion order.
    pub blocks: Vec<UserBlock>,
    /// Stored presence settings.
    pub settings: Vec<PresenceSettings>,
}

/// A handle to a shared [`Store`].
pub type SharedStore = Arc<Mutex<Store>>;

/// In-memory [`BlockRepository`] with the Postgres adapter's rules: the first
/// block wins, and listing never returns blocks against the caller.
pub struct FakeBlockRepository {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl BlockRepository for FakeBlockRepository {
    async fn block(&self, block: &UserBlock) -> Result<UserBlock, DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        if let Some(existing) = store
            .blocks
            .iter()
            .find(|b| b.blocker_id == block.blocker_id && b.blocked_id == block.blocked_id)
        {
            return Ok(*existing);
        }
        store.blocks.push(*block);
        Ok(*block)
    }

    async fn unblock(&self, blocker_id: UserId, blocked_id: UserId) -> Result<(), DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        store
            .blocks
            .retain(|b| !(b.blocker_id == blocker_id && b.blocked_id == blocked_id));
        Ok(())
    }

    async fn list_for_blocker(&self, blocker_id: UserId) -> Result<Vec<UserBlock>, DomainError> {
        let store = self.store.lock().expect("store mutex");
        let mut mine: Vec<UserBlock> = store
            .blocks
            .iter()
            .filter(|b| b.blocker_id == blocker_id)
            .copied()
            .collect();
        mine.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then(a.blocked_id.as_uuid().cmp(&b.blocked_id.as_uuid()))
        });
        Ok(mine)
    }
}

/// In-memory [`PresenceSettingsRepository`].
pub struct FakePresenceSettingsRepository {
    /// The shared store.
    pub store: SharedStore,
}

#[async_trait]
impl PresenceSettingsRepository for FakePresenceSettingsRepository {
    async fn get_or_default(&self, user_id: UserId) -> Result<PresenceSettings, DomainError> {
        let store = self.store.lock().expect("store mutex");
        Ok(store
            .settings
            .iter()
            .find(|s| s.user_id == user_id)
            .copied()
            .unwrap_or_else(|| PresenceSettings::default_for(user_id)))
    }

    async fn save(
        &self,
        settings: &PresenceSettings,
        _at: DateTime<Utc>,
    ) -> Result<PresenceSettings, DomainError> {
        let mut store = self.store.lock().expect("store mutex");
        match store
            .settings
            .iter_mut()
            .find(|s| s.user_id == settings.user_id)
        {
            Some(existing) => *existing = *settings,
            None => store.settings.push(*settings),
        }
        Ok(*settings)
    }
}

/// One call recorded by [`FakePresenceChangeNotifier`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RecordedChange {
    /// `visibility_changed(user)`.
    Visibility(UserId),
    /// `pair_changed(a, b)`.
    Pair(UserId, UserId),
}

/// A [`PresenceChangeNotifier`] that records its calls, and can be made to fail.
#[derive(Default)]
pub struct FakePresenceChangeNotifier {
    /// Every call, in order.
    pub calls: Mutex<Vec<RecordedChange>>,
    /// When `true`, every call fails with a storage error after being recorded.
    pub fail: bool,
}

impl FakePresenceChangeNotifier {
    fn result(&self) -> Result<(), DomainError> {
        if self.fail {
            Err(DomainError::Storage("notifier down".to_string()))
        } else {
            Ok(())
        }
    }
}

#[async_trait]
impl PresenceChangeNotifier for FakePresenceChangeNotifier {
    async fn visibility_changed(&self, user: UserId) -> Result<(), DomainError> {
        self.calls
            .lock()
            .expect("calls mutex")
            .push(RecordedChange::Visibility(user));
        self.result()
    }

    async fn pair_changed(&self, a: UserId, b: UserId) -> Result<(), DomainError> {
        self.calls
            .lock()
            .expect("calls mutex")
            .push(RecordedChange::Pair(a, b));
        self.result()
    }
}

//! [`UpdatePresenceSettings`]: set the caller's presence-sharing setting.

use std::sync::Arc;

use kudicall_common::{Clock, UserId};
use kudicall_domain::presence::PresenceChangeNotifier;
use kudicall_domain::privacy::{PresenceSettings, PresenceSettingsRepository};

use crate::error::UseCaseError;

/// Sets a user's own presence-sharing setting.
pub struct UpdatePresenceSettings {
    repo: Arc<dyn PresenceSettingsRepository>,
    clock: Arc<dyn Clock>,
    presence: Arc<dyn PresenceChangeNotifier>,
}

impl UpdatePresenceSettings {
    /// Builds the use case.
    pub fn new(
        repo: Arc<dyn PresenceSettingsRepository>,
        clock: Arc<dyn Clock>,
        presence: Arc<dyn PresenceChangeNotifier>,
    ) -> Self {
        Self {
            repo,
            clock,
            presence,
        }
    }

    /// Saves `share_presence` for `user_id`.
    ///
    /// # Transaction boundary
    ///
    /// A single upsert; no transaction. Presence watchers are told after it.
    ///
    /// # Idempotency
    ///
    /// Setting the same value again is a no-op in effect: the row keeps one
    /// value and the call succeeds.
    pub async fn execute(
        &self,
        user_id: UserId,
        share_presence: bool,
    ) -> Result<PresenceSettings, UseCaseError> {
        let settings = PresenceSettings {
            user_id,
            share_presence,
        };
        let saved = self.repo.save(&settings, self.clock.now()).await?;
        // Best effort, after the save: watchers see the user under the new
        // setting (hidden when it was turned off), and because the setting is
        // mutual the user's own view of everyone they watch is refreshed too.
        // A failure must not undo the setting.
        if let Err(error) = self.presence.visibility_changed(user_id).await {
            tracing::warn!(%user_id, %error, "could not push presence after a setting change");
        }
        Ok(saved)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{TimeZone, Utc};
    use kudicall_common::TestClock;

    use super::*;
    use crate::privacy::testing::{
        FakePresenceChangeNotifier, FakePresenceSettingsRepository, RecordedChange, SharedStore,
        Store,
    };

    fn world() -> (UpdatePresenceSettings, SharedStore) {
        let (uc, store, _) = world_with(FakePresenceChangeNotifier::default());
        (uc, store)
    }

    fn world_with(
        notifier: FakePresenceChangeNotifier,
    ) -> (
        UpdatePresenceSettings,
        SharedStore,
        Arc<FakePresenceChangeNotifier>,
    ) {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let notifier = Arc::new(notifier);
        let uc = UpdatePresenceSettings::new(
            Arc::new(FakePresenceSettingsRepository {
                store: store.clone(),
            }),
            Arc::new(TestClock::new(Utc.timestamp_opt(1_700_000_000, 0).unwrap())),
            notifier.clone(),
        );
        (uc, store, notifier)
    }

    #[tokio::test]
    async fn turning_sharing_off_is_saved_for_that_user_only() {
        let (uc, store) = world();
        let (me, other) = (UserId::generate(), UserId::generate());

        let saved = uc.execute(me, false).await.unwrap();

        assert!(!saved.share_presence);
        let stored = store.lock().unwrap();
        assert_eq!(stored.settings.len(), 1);
        assert_eq!(stored.settings[0].user_id, me);
        assert!(stored.settings.iter().all(|s| s.user_id != other));
    }

    #[tokio::test]
    async fn setting_the_same_value_twice_keeps_one_row() {
        let (uc, store) = world();
        let me = UserId::generate();
        uc.execute(me, false).await.unwrap();

        uc.execute(me, false).await.unwrap();

        assert_eq!(store.lock().unwrap().settings.len(), 1);
    }

    #[tokio::test]
    async fn turning_sharing_back_on_overwrites_the_choice() {
        let (uc, store) = world();
        let me = UserId::generate();
        uc.execute(me, false).await.unwrap();

        uc.execute(me, true).await.unwrap();

        let stored = store.lock().unwrap();
        assert_eq!(stored.settings.len(), 1);
        assert!(stored.settings[0].share_presence);
    }

    #[tokio::test]
    async fn changing_the_setting_tells_presence_which_user_changed() {
        let (uc, _, notifier) = world_with(FakePresenceChangeNotifier::default());
        let me = UserId::generate();
        uc.execute(me, false).await.unwrap();
        uc.execute(me, true).await.unwrap();
        assert_eq!(
            *notifier.calls.lock().unwrap(),
            vec![
                RecordedChange::Visibility(me),
                RecordedChange::Visibility(me)
            ]
        );
    }

    #[tokio::test]
    async fn a_failing_notifier_does_not_undo_the_setting() {
        let (uc, store, _) = world_with(FakePresenceChangeNotifier {
            fail: true,
            ..Default::default()
        });
        let saved = uc.execute(UserId::generate(), false).await.unwrap();
        assert!(!saved.share_presence);
        assert_eq!(store.lock().unwrap().settings.len(), 1);
    }
}

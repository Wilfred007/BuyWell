//! [`GetNotificationPreferences`]: read the caller's own notification
//! preferences.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::notification::{NotificationPreferences, NotificationPreferencesRepository};

use crate::error::UseCaseError;

/// Reads a user's own notification preferences, defaulting to all-enabled
/// if none have ever been saved.
pub struct GetNotificationPreferences {
    repo: Arc<dyn NotificationPreferencesRepository>,
}

impl GetNotificationPreferences {
    /// Build the use case over the given repository.
    pub fn new(repo: Arc<dyn NotificationPreferencesRepository>) -> Self {
        Self { repo }
    }

    /// Never errors on a user with no saved preferences — the default is a
    /// valid answer, not a not-found case.
    pub async fn execute(&self, user_id: UserId) -> Result<NotificationPreferences, UseCaseError> {
        Ok(self.repo.get_or_default(user_id).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notification::testing::{FakeNotificationPreferencesRepository, Store};
    use std::sync::Mutex;

    #[tokio::test]
    async fn returns_the_default_for_a_user_with_no_saved_preferences() {
        let store = Arc::new(Mutex::new(Store::default()));
        let uc = GetNotificationPreferences::new(Arc::new(FakeNotificationPreferencesRepository {
            store,
        }));
        let prefs = uc.execute(UserId::generate()).await.unwrap();
        assert!(prefs.wallet_transactions);
        assert!(prefs.chat_messages);
    }

    #[tokio::test]
    async fn does_not_write_a_row_on_read() {
        let store = Arc::new(Mutex::new(Store::default()));
        let uc = GetNotificationPreferences::new(Arc::new(FakeNotificationPreferencesRepository {
            store: store.clone(),
        }));
        uc.execute(UserId::generate()).await.unwrap();
        assert!(store.lock().unwrap().preferences.is_empty());
    }

    #[tokio::test]
    async fn returns_the_persisted_row_when_one_exists() {
        let user_id = UserId::generate();
        let mut saved = NotificationPreferences::default_for(user_id);
        saved.wallet_transactions = false;
        let store = Arc::new(Mutex::new(Store {
            preferences: vec![saved],
            ..Default::default()
        }));
        let uc = GetNotificationPreferences::new(Arc::new(FakeNotificationPreferencesRepository {
            store,
        }));
        let prefs = uc.execute(user_id).await.unwrap();
        assert!(!prefs.wallet_transactions);
    }
}

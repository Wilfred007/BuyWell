//! [`CreateNotification`]: the single choke point every future producer
//! (calls, wallet, chat, ...) creates an in-app notification through. Not
//! exposed over HTTP — legacy's equivalent isn't a public route either.

use std::collections::BTreeMap;
use std::sync::Arc;

use kudicall_common::{Clock, NotificationId, UserId};
use kudicall_domain::notification::{
    Notification, NotificationCategory, NotificationPreferencesRepository, NotificationRepository,
    PreferenceGate,
};

use crate::error::UseCaseError;

/// A notification a producer wants created, pending the owner's preference
/// gate.
#[derive(Debug, Clone)]
pub struct CreateNotificationCommand {
    /// The notification's owner.
    pub user_id: UserId,
    /// The event category — determines the preference gate, if any.
    pub category: NotificationCategory,
    /// Short, user-facing title.
    pub title: String,
    /// User-facing body text.
    pub message: String,
    /// Opaque key/value payload.
    pub metadata: BTreeMap<String, String>,
}

/// What happened to a [`CreateNotificationCommand`].
#[derive(Debug, Clone)]
pub enum CreateNotificationOutcome {
    /// The notification was persisted.
    Created(Notification),
    /// The owner's preferences disabled this category; nothing was
    /// persisted. Not an error — a producer honoring preferences correctly
    /// is the expected, successful case, not a failure to report.
    Suppressed,
}

/// Creates a notification, honoring the owner's preferences first.
pub struct CreateNotification {
    notifications: Arc<dyn NotificationRepository>,
    preferences: Arc<dyn NotificationPreferencesRepository>,
    clock: Arc<dyn Clock>,
}

impl CreateNotification {
    /// Build the use case over the given repositories and clock.
    pub fn new(
        notifications: Arc<dyn NotificationRepository>,
        preferences: Arc<dyn NotificationPreferencesRepository>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            notifications,
            preferences,
            clock,
        }
    }

    /// Check `cmd.user_id`'s preferences for `cmd.category`'s gate (if any);
    /// persist and return [`CreateNotificationOutcome::Created`] if allowed,
    /// otherwise [`CreateNotificationOutcome::Suppressed`] without touching
    /// the notification repository at all.
    pub async fn execute(
        &self,
        cmd: CreateNotificationCommand,
    ) -> Result<CreateNotificationOutcome, UseCaseError> {
        if let Some(gate) = cmd.category.preference_gate() {
            let prefs = self.preferences.get_or_default(cmd.user_id).await?;
            let allowed = match gate {
                PreferenceGate::ProductAlerts => prefs.product_alerts,
                PreferenceGate::WalletTransactions => prefs.wallet_transactions,
                PreferenceGate::ChatMessages => prefs.chat_messages,
            };
            if !allowed {
                return Ok(CreateNotificationOutcome::Suppressed);
            }
        }

        let notification = Notification::new(
            NotificationId::generate(),
            cmd.user_id,
            cmd.category,
            cmd.title,
            cmd.message,
            cmd.metadata,
            self.clock.now(),
        );
        let created = self.notifications.create(&notification).await?;
        Ok(CreateNotificationOutcome::Created(created))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use kudicall_common::TestClock;
    use kudicall_domain::notification::NotificationPreferences;

    use super::*;
    use crate::notification::testing::{
        FakeNotificationPreferencesRepository, FakeNotificationRepository, SharedStore, Store,
    };

    fn t0() -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap()
    }

    fn uc(store: SharedStore) -> CreateNotification {
        CreateNotification::new(
            Arc::new(FakeNotificationRepository {
                store: store.clone(),
            }),
            Arc::new(FakeNotificationPreferencesRepository { store }),
            Arc::new(TestClock::new(t0())),
        )
    }

    fn cmd(user_id: UserId, category: NotificationCategory) -> CreateNotificationCommand {
        CreateNotificationCommand {
            user_id,
            category,
            title: "title".to_string(),
            message: "message".to_string(),
            metadata: BTreeMap::new(),
        }
    }

    #[tokio::test]
    async fn a_category_with_no_gate_is_always_created() {
        let user_id = UserId::generate();
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let outcome = uc(store)
            .execute(cmd(user_id, NotificationCategory::IncomingCall))
            .await
            .unwrap();
        assert!(matches!(outcome, CreateNotificationOutcome::Created(_)));
    }

    #[tokio::test]
    async fn a_gated_category_is_created_when_the_preference_is_enabled() {
        let user_id = UserId::generate();
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let outcome = uc(store)
            .execute(cmd(user_id, NotificationCategory::ChatMessage))
            .await
            .unwrap();
        assert!(matches!(outcome, CreateNotificationOutcome::Created(_)));
    }

    #[tokio::test]
    async fn a_gated_category_is_suppressed_when_the_preference_is_disabled() {
        let user_id = UserId::generate();
        let mut prefs = NotificationPreferences::default_for(user_id);
        prefs.chat_messages = false;
        let store: SharedStore = Arc::new(Mutex::new(Store {
            preferences: vec![prefs],
            ..Default::default()
        }));
        let outcome = uc(store.clone())
            .execute(cmd(user_id, NotificationCategory::ChatMessage))
            .await
            .unwrap();
        assert!(matches!(outcome, CreateNotificationOutcome::Suppressed));
        assert!(store.lock().unwrap().notifications.is_empty());
    }

    #[tokio::test]
    async fn suppressing_one_category_does_not_affect_an_ungated_one() {
        let user_id = UserId::generate();
        let mut prefs = NotificationPreferences::default_for(user_id);
        prefs.wallet_transactions = false;
        let store: SharedStore = Arc::new(Mutex::new(Store {
            preferences: vec![prefs],
            ..Default::default()
        }));
        let outcome = uc(store)
            .execute(cmd(user_id, NotificationCategory::WalletDeposit))
            .await
            .unwrap();
        assert!(matches!(outcome, CreateNotificationOutcome::Created(_)));
    }
}

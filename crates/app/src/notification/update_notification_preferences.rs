//! [`UpdateNotificationPreferences`]: partially update the caller's own
//! notification preferences.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::notification::{NotificationPreferences, NotificationPreferencesRepository};

use crate::error::UseCaseError;

/// A partial preferences update. `None` on a field leaves it unchanged.
pub struct UpdateNotificationPreferencesCommand {
    /// The caller's own id.
    pub user_id: UserId,
    /// New order-status-updates setting, if changing.
    pub order_status_updates: Option<bool>,
    /// New promotional-offers setting, if changing.
    pub promotional_offers: Option<bool>,
    /// New product-alerts setting, if changing.
    pub product_alerts: Option<bool>,
    /// New post-activities setting, if changing.
    pub post_activities: Option<bool>,
    /// New chat-messages setting, if changing.
    pub chat_messages: Option<bool>,
    /// New wallet-transactions setting, if changing.
    pub wallet_transactions: Option<bool>,
}

/// Merges a partial update onto the caller's current-or-default notification
/// preferences and persists it.
pub struct UpdateNotificationPreferences {
    repo: Arc<dyn NotificationPreferencesRepository>,
}

impl UpdateNotificationPreferences {
    /// Build the use case over the given repository.
    pub fn new(repo: Arc<dyn NotificationPreferencesRepository>) -> Self {
        Self { repo }
    }

    /// Never errors on a user with no saved preferences — the merge starts
    /// from the default.
    pub async fn execute(
        &self,
        cmd: UpdateNotificationPreferencesCommand,
    ) -> Result<NotificationPreferences, UseCaseError> {
        let mut prefs = self.repo.get_or_default(cmd.user_id).await?;

        if let Some(v) = cmd.order_status_updates {
            prefs.order_status_updates = v;
        }
        if let Some(v) = cmd.promotional_offers {
            prefs.promotional_offers = v;
        }
        if let Some(v) = cmd.product_alerts {
            prefs.product_alerts = v;
        }
        if let Some(v) = cmd.post_activities {
            prefs.post_activities = v;
        }
        if let Some(v) = cmd.chat_messages {
            prefs.chat_messages = v;
        }
        if let Some(v) = cmd.wallet_transactions {
            prefs.wallet_transactions = v;
        }

        Ok(self.repo.update(&prefs).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notification::testing::{FakeNotificationPreferencesRepository, Store};
    use std::sync::Mutex;

    fn empty_command(user_id: UserId) -> UpdateNotificationPreferencesCommand {
        UpdateNotificationPreferencesCommand {
            user_id,
            order_status_updates: None,
            promotional_offers: None,
            product_alerts: None,
            post_activities: None,
            chat_messages: None,
            wallet_transactions: None,
        }
    }

    #[tokio::test]
    async fn sets_only_the_field_provided() {
        let store = Arc::new(Mutex::new(Store::default()));
        let uc =
            UpdateNotificationPreferences::new(Arc::new(FakeNotificationPreferencesRepository {
                store: store.clone(),
            }));
        let user_id = UserId::generate();
        let updated = uc
            .execute(UpdateNotificationPreferencesCommand {
                wallet_transactions: Some(false),
                ..empty_command(user_id)
            })
            .await
            .unwrap();
        assert!(!updated.wallet_transactions);
        assert!(updated.chat_messages);
        assert!(updated.order_status_updates);
    }

    #[tokio::test]
    async fn a_second_partial_update_preserves_the_first() {
        let store = Arc::new(Mutex::new(Store::default()));
        let uc =
            UpdateNotificationPreferences::new(Arc::new(FakeNotificationPreferencesRepository {
                store: store.clone(),
            }));
        let user_id = UserId::generate();
        uc.execute(UpdateNotificationPreferencesCommand {
            wallet_transactions: Some(false),
            ..empty_command(user_id)
        })
        .await
        .unwrap();
        let updated = uc
            .execute(UpdateNotificationPreferencesCommand {
                chat_messages: Some(false),
                ..empty_command(user_id)
            })
            .await
            .unwrap();
        assert!(!updated.wallet_transactions);
        assert!(!updated.chat_messages);
    }
}

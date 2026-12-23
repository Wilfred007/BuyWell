//! [`GetPresenceSettings`]: read the caller's presence-sharing setting.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::privacy::{PresenceSettings, PresenceSettingsRepository};

use crate::error::UseCaseError;

/// Reads a user's own presence-sharing setting.
pub struct GetPresenceSettings {
    repo: Arc<dyn PresenceSettingsRepository>,
}

impl GetPresenceSettings {
    /// Builds the use case.
    pub fn new(repo: Arc<dyn PresenceSettingsRepository>) -> Self {
        Self { repo }
    }

    /// The saved setting, or sharing-on if the user never chose. A single
    /// read with no side effect.
    pub async fn execute(&self, user_id: UserId) -> Result<PresenceSettings, UseCaseError> {
        Ok(self.repo.get_or_default(user_id).await?)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::privacy::testing::{FakePresenceSettingsRepository, SharedStore, Store};

    #[tokio::test]
    async fn a_user_who_never_chose_shares_presence() {
        let store: SharedStore = Arc::new(Mutex::new(Store::default()));
        let uc = GetPresenceSettings::new(Arc::new(FakePresenceSettingsRepository { store }));

        let settings = uc.execute(UserId::generate()).await.unwrap();

        assert!(settings.share_presence);
    }

    #[tokio::test]
    async fn a_saved_choice_is_returned() {
        let user = UserId::generate();
        let store: SharedStore = Arc::new(Mutex::new(Store {
            settings: vec![PresenceSettings {
                user_id: user,
                share_presence: false,
            }],
            ..Default::default()
        }));
        let uc = GetPresenceSettings::new(Arc::new(FakePresenceSettingsRepository { store }));

        assert!(!uc.execute(user).await.unwrap().share_presence);
    }
}

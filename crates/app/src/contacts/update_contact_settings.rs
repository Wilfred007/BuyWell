//! [`UpdateContactSettings`]: partially update the caller's own discovery
//! settings.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::contacts::{ContactDiscoveryProfile, ContactDiscoveryRepository};

use crate::error::UseCaseError;

/// A partial settings update. `None` on a field leaves it unchanged.
pub struct UpdateContactSettingsCommand {
    /// The caller's own id.
    pub user_id: UserId,
    /// New discoverability, if changing.
    pub discoverable_by_phone: Option<bool>,
    /// New sync-enabled flag, if changing.
    pub contact_sync_enabled: Option<bool>,
}

/// Merges a partial update onto the caller's current discovery settings and
/// persists it.
pub struct UpdateContactSettings {
    repo: Arc<dyn ContactDiscoveryRepository>,
}

impl UpdateContactSettings {
    /// Build the use case over the given repository.
    pub fn new(repo: Arc<dyn ContactDiscoveryRepository>) -> Self {
        Self { repo }
    }

    /// # Errors
    /// [`UseCaseError::ContactDiscoveryProfileNotFound`] if the caller has no
    /// profile yet.
    pub async fn execute(
        &self,
        cmd: UpdateContactSettingsCommand,
    ) -> Result<ContactDiscoveryProfile, UseCaseError> {
        let mut profile = self
            .repo
            .find_by_user(cmd.user_id)
            .await?
            .ok_or(UseCaseError::ContactDiscoveryProfileNotFound)?;

        if let Some(v) = cmd.discoverable_by_phone {
            profile.discoverable_by_phone = v;
        }
        if let Some(v) = cmd.contact_sync_enabled {
            profile.contact_sync_enabled = v;
        }

        self.repo.upsert_settings(&profile).await?;
        Ok(profile)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contacts::testing::{FakeContactDiscoveryRepository, Store};
    use kudicall_domain::contacts::PhoneHash;
    use kudicall_domain::identity::PhoneNumber;
    use std::sync::Mutex;

    fn seeded() -> (Arc<Mutex<Store>>, UserId) {
        let phone = PhoneNumber::parse("+2348012345678").unwrap();
        let hash = PhoneHash::from_phone_number(&phone);
        let user_id = UserId::generate();
        let profile = ContactDiscoveryProfile::new(user_id, hash);
        (
            Arc::new(Mutex::new(Store {
                discovery_profiles: vec![profile],
                ..Default::default()
            })),
            user_id,
        )
    }

    #[tokio::test]
    async fn sets_only_the_field_provided() {
        let (store, user_id) = seeded();
        let uc = UpdateContactSettings::new(Arc::new(FakeContactDiscoveryRepository {
            store: store.clone(),
        }));
        let updated = uc
            .execute(UpdateContactSettingsCommand {
                user_id,
                discoverable_by_phone: Some(false),
                contact_sync_enabled: None,
            })
            .await
            .unwrap();
        assert!(!updated.discoverable_by_phone);
        assert!(!updated.contact_sync_enabled);
    }

    #[tokio::test]
    async fn a_second_partial_update_preserves_the_first() {
        let (store, user_id) = seeded();
        let uc = UpdateContactSettings::new(Arc::new(FakeContactDiscoveryRepository {
            store: store.clone(),
        }));
        uc.execute(UpdateContactSettingsCommand {
            user_id,
            discoverable_by_phone: Some(false),
            contact_sync_enabled: None,
        })
        .await
        .unwrap();
        let updated = uc
            .execute(UpdateContactSettingsCommand {
                user_id,
                discoverable_by_phone: None,
                contact_sync_enabled: Some(true),
            })
            .await
            .unwrap();
        assert!(!updated.discoverable_by_phone);
        assert!(updated.contact_sync_enabled);
    }

    #[tokio::test]
    async fn errors_when_no_profile_exists() {
        let store = Arc::new(Mutex::new(Store::default()));
        let uc = UpdateContactSettings::new(Arc::new(FakeContactDiscoveryRepository { store }));
        let err = uc
            .execute(UpdateContactSettingsCommand {
                user_id: UserId::generate(),
                discoverable_by_phone: Some(true),
                contact_sync_enabled: None,
            })
            .await
            .unwrap_err();
        assert!(matches!(err, UseCaseError::ContactDiscoveryProfileNotFound));
    }
}

//! [`GetContactSettings`]: read the caller's own discovery settings.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::contacts::{ContactDiscoveryProfile, ContactDiscoveryRepository};

use crate::error::UseCaseError;

/// Reads a user's own contact-discovery profile.
pub struct GetContactSettings {
    repo: Arc<dyn ContactDiscoveryRepository>,
}

impl GetContactSettings {
    /// Build the use case over the given repository.
    pub fn new(repo: Arc<dyn ContactDiscoveryRepository>) -> Self {
        Self { repo }
    }

    /// # Errors
    /// [`UseCaseError::ContactDiscoveryProfileNotFound`] if the caller has no
    /// profile yet — see that variant's doc comment for why this should not
    /// happen in practice.
    pub async fn execute(&self, user_id: UserId) -> Result<ContactDiscoveryProfile, UseCaseError> {
        self.repo
            .find_by_user(user_id)
            .await?
            .ok_or(UseCaseError::ContactDiscoveryProfileNotFound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::contacts::testing::{FakeContactDiscoveryRepository, Store};
    use kudicall_domain::contacts::PhoneHash;
    use kudicall_domain::identity::PhoneNumber;
    use std::sync::Mutex;

    #[tokio::test]
    async fn returns_the_profile_when_it_exists() {
        let phone = PhoneNumber::parse("+2348012345678").unwrap();
        let hash = PhoneHash::from_phone_number(&phone);
        let user_id = UserId::generate();
        let profile = ContactDiscoveryProfile::new(user_id, hash);
        let store = Arc::new(Mutex::new(Store {
            discovery_profiles: vec![profile],
            ..Default::default()
        }));
        let uc = GetContactSettings::new(Arc::new(FakeContactDiscoveryRepository { store }));
        let found = uc.execute(user_id).await.unwrap();
        assert_eq!(found.user_id, user_id);
    }

    #[tokio::test]
    async fn errors_when_no_profile_exists() {
        let store = Arc::new(Mutex::new(Store::default()));
        let uc = GetContactSettings::new(Arc::new(FakeContactDiscoveryRepository { store }));
        let err = uc.execute(UserId::generate()).await.unwrap_err();
        assert!(matches!(err, UseCaseError::ContactDiscoveryProfileNotFound));
    }
}

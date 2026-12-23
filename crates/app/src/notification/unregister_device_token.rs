//! [`UnregisterDeviceToken`]: remove one of the caller's own device tokens.

use std::sync::Arc;

use kudicall_common::{DeviceTokenId, UserId};
use kudicall_domain::notification::DeviceTokenRepository;

use crate::error::UseCaseError;

/// Removes a device token owned by the caller.
pub struct UnregisterDeviceToken {
    repo: Arc<dyn DeviceTokenRepository>,
}

impl UnregisterDeviceToken {
    /// Build the use case over the given repository.
    pub fn new(repo: Arc<dyn DeviceTokenRepository>) -> Self {
        Self { repo }
    }

    /// # Errors
    /// [`kudicall_domain::error::DomainError::DeviceTokenNotFound`] if `id`
    /// does not exist or does not belong to `user_id` — this is the
    /// caller's own resource, so a plain 404 is honest here, unlike the
    /// auth path's uniform-401 no-oracle pattern (which exists specifically
    /// to avoid leaking *others'* account state).
    pub async fn execute(&self, user_id: UserId, id: DeviceTokenId) -> Result<(), UseCaseError> {
        self.repo.revoke(user_id, id).await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notification::register_device_token::{
        RegisterDeviceToken, RegisterDeviceTokenCommand,
    };
    use crate::notification::testing::{FakeDeviceTokenRepository, Store};
    use kudicall_common::TestClock;
    use kudicall_domain::error::DomainError;
    use kudicall_domain::notification::{Platform, TokenKind};
    use std::sync::Mutex;

    fn t0() -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap()
    }

    #[tokio::test]
    async fn removes_an_owned_token() {
        let store = Arc::new(Mutex::new(Store::default()));
        let repo = Arc::new(FakeDeviceTokenRepository {
            store: store.clone(),
        });
        let register = RegisterDeviceToken::new(repo.clone(), Arc::new(TestClock::new(t0())));
        let user_id = UserId::generate();
        let token = register
            .execute(RegisterDeviceTokenCommand {
                user_id,
                platform: Platform::Ios,
                kind: TokenKind::Regular,
                token: "token-a".to_string(),
                device_identifier: "device-a".to_string(),
            })
            .await
            .unwrap();

        let uc = UnregisterDeviceToken::new(repo.clone());
        uc.execute(user_id, token.id).await.unwrap();
        assert!(repo.list_for_user(user_id).await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn unregistering_an_unknown_id_returns_not_found() {
        let store = Arc::new(Mutex::new(Store::default()));
        let uc = UnregisterDeviceToken::new(Arc::new(FakeDeviceTokenRepository { store }));
        let err = uc
            .execute(UserId::generate(), DeviceTokenId::generate())
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::DeviceTokenNotFound)
        ));
    }

    #[tokio::test]
    async fn unregistering_another_users_token_returns_not_found() {
        let store = Arc::new(Mutex::new(Store::default()));
        let repo = Arc::new(FakeDeviceTokenRepository {
            store: store.clone(),
        });
        let register = RegisterDeviceToken::new(repo.clone(), Arc::new(TestClock::new(t0())));
        let owner = UserId::generate();
        let attacker = UserId::generate();
        let token = register
            .execute(RegisterDeviceTokenCommand {
                user_id: owner,
                platform: Platform::Ios,
                kind: TokenKind::Regular,
                token: "token-a".to_string(),
                device_identifier: "device-a".to_string(),
            })
            .await
            .unwrap();

        let uc = UnregisterDeviceToken::new(repo.clone());
        let err = uc.execute(attacker, token.id).await.unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::DeviceTokenNotFound)
        ));
        // still present for the real owner
        assert_eq!(repo.list_for_user(owner).await.unwrap().len(), 1);
    }
}

//! [`ListDeviceTokens`]: list the caller's own registered device tokens.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::notification::{DeviceToken, DeviceTokenRepository};

use crate::error::UseCaseError;

/// Lists a user's own registered device tokens.
pub struct ListDeviceTokens {
    repo: Arc<dyn DeviceTokenRepository>,
}

impl ListDeviceTokens {
    /// Build the use case over the given repository.
    pub fn new(repo: Arc<dyn DeviceTokenRepository>) -> Self {
        Self { repo }
    }

    /// Never errors on an empty result — an empty `Vec` is a valid answer.
    pub async fn execute(&self, user_id: UserId) -> Result<Vec<DeviceToken>, UseCaseError> {
        Ok(self.repo.list_for_user(user_id).await?)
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
    use kudicall_domain::notification::{Platform, TokenKind};
    use std::sync::Mutex;

    fn t0() -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap()
    }

    #[tokio::test]
    async fn returns_only_the_calling_users_tokens() {
        let store = Arc::new(Mutex::new(Store::default()));
        let repo = Arc::new(FakeDeviceTokenRepository {
            store: store.clone(),
        });
        let register = RegisterDeviceToken::new(repo.clone(), Arc::new(TestClock::new(t0())));
        let user_a = UserId::generate();
        let user_b = UserId::generate();
        register
            .execute(RegisterDeviceTokenCommand {
                user_id: user_a,
                platform: Platform::Ios,
                kind: TokenKind::Regular,
                token: "token-a".to_string(),
                device_identifier: "device-a".to_string(),
            })
            .await
            .unwrap();
        register
            .execute(RegisterDeviceTokenCommand {
                user_id: user_b,
                platform: Platform::Android,
                kind: TokenKind::Regular,
                token: "token-b".to_string(),
                device_identifier: "device-b".to_string(),
            })
            .await
            .unwrap();

        let uc = ListDeviceTokens::new(repo);
        let tokens = uc.execute(user_a).await.unwrap();
        assert_eq!(tokens.len(), 1);
        assert_eq!(tokens[0].user_id, user_a);
    }

    #[tokio::test]
    async fn returns_empty_for_a_user_with_no_tokens() {
        let store = Arc::new(Mutex::new(Store::default()));
        let uc = ListDeviceTokens::new(Arc::new(FakeDeviceTokenRepository { store }));
        let tokens = uc.execute(UserId::generate()).await.unwrap();
        assert!(tokens.is_empty());
    }
}

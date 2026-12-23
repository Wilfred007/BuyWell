//! [`UnregisterDeviceByIdentifier`]: remove the caller's tokens for one
//! physical device, addressed by the client's own device identifier.

use std::sync::Arc;

use kudicall_common::UserId;
use kudicall_domain::notification::{DeviceIdentifier, DeviceTokenRepository, TokenKind};

use crate::error::UseCaseError;

/// Removes the caller's tokens for a device without needing the server-side
/// token id. Logout and account switch use this: the client always knows its
/// own device identifier, but a token registered before the id was returned
/// to it (or by an older client build) has no id it can quote.
pub struct UnregisterDeviceByIdentifier {
    repo: Arc<dyn DeviceTokenRepository>,
}

impl UnregisterDeviceByIdentifier {
    /// Build the use case over the given repository.
    pub fn new(repo: Arc<dyn DeviceTokenRepository>) -> Self {
        Self { repo }
    }

    /// Delete the caller's tokens for `device_identifier`. `kind` limits the
    /// delete to one kind; `None` removes the regular and the VoIP token.
    ///
    /// # Errors
    /// [`kudicall_domain::error::DomainError::InvalidDeviceIdentifier`] if the
    /// identifier fails validation, and
    /// [`kudicall_domain::error::DomainError::DeviceTokenNotFound`] if the
    /// caller has no matching token. Only the caller's own rows are ever
    /// considered, so a 404 reveals nothing about anyone else.
    pub async fn execute(
        &self,
        user_id: UserId,
        device_identifier: &str,
        kind: Option<TokenKind>,
    ) -> Result<(), UseCaseError> {
        let device_identifier = DeviceIdentifier::parse(device_identifier)?;
        self.repo
            .revoke_by_device_identifier(user_id, &device_identifier, kind)
            .await?;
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
    use kudicall_domain::notification::Platform;
    use std::sync::Mutex;

    fn t0() -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap()
    }

    async fn register(
        uc: &RegisterDeviceToken,
        user_id: UserId,
        kind: TokenKind,
        device: &str,
        token: &str,
    ) {
        uc.execute(RegisterDeviceTokenCommand {
            user_id,
            platform: Platform::Ios,
            kind,
            token: token.to_string(),
            device_identifier: device.to_string(),
        })
        .await
        .unwrap();
    }

    fn setup() -> (
        Arc<Mutex<Store>>,
        RegisterDeviceToken,
        UnregisterDeviceByIdentifier,
    ) {
        let store = Arc::new(Mutex::new(Store::default()));
        let repo = Arc::new(FakeDeviceTokenRepository {
            store: store.clone(),
        });
        (
            store,
            RegisterDeviceToken::new(repo.clone(), Arc::new(TestClock::new(t0()))),
            UnregisterDeviceByIdentifier::new(repo),
        )
    }

    #[tokio::test]
    async fn without_a_kind_it_removes_both_tokens_of_that_device_only() {
        let (store, register_uc, uc) = setup();
        let user_id = UserId::generate();
        register(
            &register_uc,
            user_id,
            TokenKind::Regular,
            "iphone-1",
            "apns",
        )
        .await;
        register(
            &register_uc,
            user_id,
            TokenKind::Voip,
            "iphone-1",
            "pushkit",
        )
        .await;
        register(
            &register_uc,
            user_id,
            TokenKind::Regular,
            "ipad-1",
            "apns-ipad",
        )
        .await;

        uc.execute(user_id, "iphone-1", None).await.unwrap();

        let left = &store.lock().unwrap().device_tokens;
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].device_identifier.as_str(), "ipad-1");
    }

    #[tokio::test]
    async fn with_a_kind_it_leaves_the_other_kind_alone() {
        let (store, register_uc, uc) = setup();
        let user_id = UserId::generate();
        register(
            &register_uc,
            user_id,
            TokenKind::Regular,
            "iphone-1",
            "apns",
        )
        .await;
        register(
            &register_uc,
            user_id,
            TokenKind::Voip,
            "iphone-1",
            "pushkit",
        )
        .await;

        uc.execute(user_id, "iphone-1", Some(TokenKind::Voip))
            .await
            .unwrap();

        let left = &store.lock().unwrap().device_tokens;
        assert_eq!(left.len(), 1);
        assert_eq!(left[0].kind, TokenKind::Regular);
    }

    #[tokio::test]
    async fn another_users_device_identifier_is_not_found_and_untouched() {
        let (store, register_uc, uc) = setup();
        let owner = UserId::generate();
        register(&register_uc, owner, TokenKind::Regular, "iphone-1", "apns").await;

        let err = uc
            .execute(UserId::generate(), "iphone-1", None)
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::DeviceTokenNotFound)
        ));
        assert_eq!(store.lock().unwrap().device_tokens.len(), 1);
    }

    #[tokio::test]
    async fn an_invalid_identifier_is_rejected_before_touching_the_repository() {
        let (_store, _register_uc, uc) = setup();
        let err = uc
            .execute(UserId::generate(), "   ", None)
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InvalidDeviceIdentifier)
        ));
    }
}

//! [`RegisterDeviceToken`]: register or update a push device token.

use std::sync::Arc;

use kudicall_common::{Clock, DeviceTokenId, UserId};
use kudicall_domain::error::DomainError;
use kudicall_domain::notification::{
    DeviceIdentifier, DeviceToken, DeviceTokenRepository, Platform, PushToken, TokenKind,
};

use crate::error::UseCaseError;

/// A device-token registration request. Raw strings — parsed into value
/// objects inside [`RegisterDeviceToken::execute`].
#[derive(Debug)]
pub struct RegisterDeviceTokenCommand {
    /// The caller's own id.
    pub user_id: UserId,
    /// Which push transport this token belongs to.
    pub platform: Platform,
    /// Whether this is the regular token or the PushKit (VoIP) one. VoIP is
    /// only valid on [`Platform::Ios`].
    pub kind: TokenKind,
    /// The raw provider registration token.
    pub token: String,
    /// The raw client-generated device identifier.
    pub device_identifier: String,
}

/// Registers a device token, upserting on `(user_id, device_identifier)`
/// within its kind, so a regular and a VoIP token for the same device coexist.
pub struct RegisterDeviceToken {
    repo: Arc<dyn DeviceTokenRepository>,
    clock: Arc<dyn Clock>,
}

impl RegisterDeviceToken {
    /// Build the use case over the given repository and clock.
    pub fn new(repo: Arc<dyn DeviceTokenRepository>, clock: Arc<dyn Clock>) -> Self {
        Self { repo, clock }
    }

    /// # Errors
    /// [`DomainError::InvalidPushToken`] or
    /// [`DomainError::InvalidDeviceIdentifier`] if either raw string fails
    /// validation. [`DomainError::InvalidPushToken`] is also returned for a
    /// VoIP token on a non-iOS platform; the api layer rejects that earlier
    /// with a field error, so this is the backstop for any other caller.
    pub async fn execute(
        &self,
        cmd: RegisterDeviceTokenCommand,
    ) -> Result<DeviceToken, UseCaseError> {
        if cmd.kind == TokenKind::Voip && cmd.platform != Platform::Ios {
            return Err(DomainError::InvalidPushToken.into());
        }
        let token = PushToken::parse(&cmd.token)?;
        let device_identifier = DeviceIdentifier::parse(&cmd.device_identifier)?;
        let now = self.clock.now();
        let device_token = DeviceToken::new(
            DeviceTokenId::generate(),
            cmd.user_id,
            cmd.platform,
            token,
            device_identifier,
            now,
        )
        .with_kind(cmd.kind);
        Ok(self.repo.register(&device_token).await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::notification::testing::{FakeDeviceTokenRepository, Store};
    use kudicall_common::TestClock;
    use kudicall_domain::error::DomainError;
    use std::sync::Mutex;

    fn t0() -> chrono::DateTime<chrono::Utc> {
        chrono::DateTime::from_timestamp(1_700_000_000, 0).unwrap()
    }

    #[tokio::test]
    async fn registers_a_fresh_token() {
        let store = Arc::new(Mutex::new(Store::default()));
        let uc = RegisterDeviceToken::new(
            Arc::new(FakeDeviceTokenRepository {
                store: store.clone(),
            }),
            Arc::new(TestClock::new(t0())),
        );
        let user_id = UserId::generate();
        let result = uc
            .execute(RegisterDeviceTokenCommand {
                user_id,
                platform: Platform::Android,
                kind: TokenKind::Regular,
                token: "a-real-looking-token".to_string(),
                device_identifier: "device-abc".to_string(),
            })
            .await
            .unwrap();
        assert_eq!(result.user_id, user_id);
        assert_eq!(store.lock().unwrap().device_tokens.len(), 1);
    }

    #[tokio::test]
    async fn reregistering_the_same_device_updates_in_place() {
        let store = Arc::new(Mutex::new(Store::default()));
        let uc = RegisterDeviceToken::new(
            Arc::new(FakeDeviceTokenRepository {
                store: store.clone(),
            }),
            Arc::new(TestClock::new(t0())),
        );
        let user_id = UserId::generate();
        let first = uc
            .execute(RegisterDeviceTokenCommand {
                user_id,
                platform: Platform::Ios,
                kind: TokenKind::Regular,
                token: "token-one".to_string(),
                device_identifier: "device-abc".to_string(),
            })
            .await
            .unwrap();
        let second = uc
            .execute(RegisterDeviceTokenCommand {
                user_id,
                platform: Platform::Ios,
                kind: TokenKind::Regular,
                token: "token-two".to_string(),
                device_identifier: "device-abc".to_string(),
            })
            .await
            .unwrap();
        assert_eq!(first.id, second.id);
        assert_eq!(second.token.as_str(), "token-two");
        assert_eq!(store.lock().unwrap().device_tokens.len(), 1);
    }

    #[tokio::test]
    async fn rejects_an_empty_token() {
        let store = Arc::new(Mutex::new(Store::default()));
        let uc = RegisterDeviceToken::new(
            Arc::new(FakeDeviceTokenRepository { store }),
            Arc::new(TestClock::new(t0())),
        );
        let err = uc
            .execute(RegisterDeviceTokenCommand {
                user_id: UserId::generate(),
                platform: Platform::Web,
                kind: TokenKind::Regular,
                token: "".to_string(),
                device_identifier: "device-abc".to_string(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InvalidPushToken)
        ));
    }

    #[tokio::test]
    async fn rejects_an_empty_device_identifier() {
        let store = Arc::new(Mutex::new(Store::default()));
        let uc = RegisterDeviceToken::new(
            Arc::new(FakeDeviceTokenRepository { store }),
            Arc::new(TestClock::new(t0())),
        );
        let err = uc
            .execute(RegisterDeviceTokenCommand {
                user_id: UserId::generate(),
                platform: Platform::Web,
                kind: TokenKind::Regular,
                token: "a-real-looking-token".to_string(),
                device_identifier: "".to_string(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InvalidDeviceIdentifier)
        ));
    }

    #[tokio::test]
    async fn a_voip_token_is_stored_next_to_the_regular_one_for_the_same_device() {
        let store = Arc::new(Mutex::new(Store::default()));
        let uc = RegisterDeviceToken::new(
            Arc::new(FakeDeviceTokenRepository {
                store: store.clone(),
            }),
            Arc::new(TestClock::new(t0())),
        );
        let user_id = UserId::generate();
        let regular = uc
            .execute(RegisterDeviceTokenCommand {
                user_id,
                platform: Platform::Ios,
                kind: TokenKind::Regular,
                token: "apns-regular".to_string(),
                device_identifier: "iphone-1".to_string(),
            })
            .await
            .unwrap();
        let voip = uc
            .execute(RegisterDeviceTokenCommand {
                user_id,
                platform: Platform::Ios,
                kind: TokenKind::Voip,
                token: "pushkit-voip".to_string(),
                device_identifier: "iphone-1".to_string(),
            })
            .await
            .unwrap();
        assert_ne!(regular.id, voip.id);
        assert_eq!(voip.kind, TokenKind::Voip);
        let stored = store.lock().unwrap();
        assert_eq!(stored.device_tokens.len(), 2);
        let kept = stored
            .device_tokens
            .iter()
            .find(|t| t.kind == TokenKind::Regular)
            .unwrap();
        assert_eq!(kept.token.as_str(), "apns-regular");
    }

    #[tokio::test]
    async fn a_voip_token_on_a_non_ios_platform_is_rejected() {
        let store = Arc::new(Mutex::new(Store::default()));
        let uc = RegisterDeviceToken::new(
            Arc::new(FakeDeviceTokenRepository {
                store: store.clone(),
            }),
            Arc::new(TestClock::new(t0())),
        );
        let err = uc
            .execute(RegisterDeviceTokenCommand {
                user_id: UserId::generate(),
                platform: Platform::Android,
                kind: TokenKind::Voip,
                token: "fcm-token".to_string(),
                device_identifier: "pixel-1".to_string(),
            })
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            UseCaseError::Domain(DomainError::InvalidPushToken)
        ));
        assert!(store.lock().unwrap().device_tokens.is_empty());
    }
}

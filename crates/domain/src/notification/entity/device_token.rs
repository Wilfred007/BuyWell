//! The [`DeviceToken`] entity: a registered push-notification device.

use chrono::{DateTime, Utc};
use kudicall_common::{DeviceTokenId, UserId};

use crate::notification::value_object::{DeviceIdentifier, Platform, PushToken, TokenKind};

/// A device able to receive push notifications. Regular tokens are one row
/// per `(user_id, device_identifier)`, and a device may additionally hold one
/// VoIP token under the same identifier. A user may hold several devices
/// (phone, tablet, web), each tracked independently.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceToken {
    /// This device token's id.
    pub id: DeviceTokenId,
    /// The user this device belongs to.
    pub user_id: UserId,
    /// Which push transport this token belongs to.
    pub platform: Platform,
    /// Whether this is the regular token or the PushKit (VoIP) one.
    pub kind: TokenKind,
    /// The provider registration token.
    pub token: PushToken,
    /// Client-generated identifier for this physical device — the upsert
    /// key on re-registration.
    pub device_identifier: DeviceIdentifier,
    /// When this row was first created.
    pub created_at: DateTime<Utc>,
    /// When this row was last updated (a re-registration bumps this).
    pub updated_at: DateTime<Utc>,
}

impl DeviceToken {
    /// Build a freshly registered regular device token. `now` is supplied by
    /// the caller's injected `Clock` (never `Utc::now()` here).
    pub fn new(
        id: DeviceTokenId,
        user_id: UserId,
        platform: Platform,
        token: PushToken,
        device_identifier: DeviceIdentifier,
        now: DateTime<Utc>,
    ) -> Self {
        Self {
            id,
            user_id,
            platform,
            kind: TokenKind::Regular,
            token,
            device_identifier,
            created_at: now,
            updated_at: now,
        }
    }

    /// Mark this token as the given kind. VoIP is only meaningful on iOS, and
    /// the caller (the register use case) is what enforces that.
    pub fn with_kind(mut self, kind: TokenKind) -> Self {
        self.kind = kind;
        self
    }
}

/// Pick which of a user's tokens an incoming-call push goes to.
///
/// An iOS device that has a VoIP token is rung through it and its regular
/// token is skipped: a regular APNs token sent through the VoIP channel is
/// rejected by APNs. An iOS device with no VoIP token keeps its regular one,
/// which is what happened before VoIP tokens could be registered, so
/// nothing that used to be attempted stops being attempted. Other platforms
/// use their regular token. A VoIP token on a non-iOS row is never used.
pub fn select_call_targets(tokens: Vec<DeviceToken>) -> Vec<DeviceToken> {
    let voip_devices: Vec<DeviceIdentifier> = tokens
        .iter()
        .filter(|t| t.kind == TokenKind::Voip && t.platform == Platform::Ios)
        .map(|t| t.device_identifier.clone())
        .collect();
    tokens
        .into_iter()
        .filter(|t| match t.kind {
            TokenKind::Voip => t.platform == Platform::Ios,
            TokenKind::Regular => {
                !(t.platform == Platform::Ios && voip_devices.contains(&t.device_identifier))
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_device_token_has_matching_created_and_updated_at() {
        let now = DateTime::from_timestamp(1_700_000_000, 0).unwrap();
        let token = DeviceToken::new(
            DeviceTokenId::generate(),
            UserId::generate(),
            Platform::Android,
            PushToken::parse("a-real-looking-token").unwrap(),
            DeviceIdentifier::parse("device-abc").unwrap(),
            now,
        );
        assert_eq!(token.created_at, now);
        assert_eq!(token.updated_at, now);
        assert_eq!(token.platform, Platform::Android);
        assert_eq!(token.kind, TokenKind::Regular);
    }

    fn token(platform: Platform, kind: TokenKind, device: &str) -> DeviceToken {
        let now = DateTime::from_timestamp(1_700_000_000, 0).unwrap();
        DeviceToken::new(
            DeviceTokenId::generate(),
            UserId::generate(),
            platform,
            PushToken::parse("a-real-looking-token").unwrap(),
            DeviceIdentifier::parse(device).unwrap(),
            now,
        )
        .with_kind(kind)
    }

    #[test]
    fn an_ios_device_with_a_voip_token_is_rung_only_through_it() {
        let regular = token(Platform::Ios, TokenKind::Regular, "phone");
        let voip = token(Platform::Ios, TokenKind::Voip, "phone");
        let picked = select_call_targets(vec![regular, voip.clone()]);
        assert_eq!(picked, vec![voip]);
    }

    #[test]
    fn an_ios_device_without_a_voip_token_keeps_its_regular_one() {
        let regular = token(Platform::Ios, TokenKind::Regular, "phone");
        assert_eq!(select_call_targets(vec![regular.clone()]), vec![regular]);
    }

    #[test]
    fn a_voip_token_on_one_device_does_not_hide_another_devices_regular_token() {
        let phone_voip = token(Platform::Ios, TokenKind::Voip, "phone");
        let ipad_regular = token(Platform::Ios, TokenKind::Regular, "ipad");
        let android = token(Platform::Android, TokenKind::Regular, "pixel");
        let picked = select_call_targets(vec![
            phone_voip.clone(),
            ipad_regular.clone(),
            android.clone(),
        ]);
        assert_eq!(picked, vec![phone_voip, ipad_regular, android]);
    }

    #[test]
    fn a_voip_token_on_a_non_ios_row_is_never_used() {
        let android_regular = token(Platform::Android, TokenKind::Regular, "pixel");
        let stray_voip = token(Platform::Android, TokenKind::Voip, "pixel");
        let picked = select_call_targets(vec![android_regular.clone(), stray_voip]);
        assert_eq!(picked, vec![android_regular]);
    }
}

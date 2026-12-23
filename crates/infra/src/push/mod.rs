//! Push adapters for platform-aware FCM and APNs VoIP delivery.

pub mod apns;
pub mod fcm;

use kudicall_domain::error::DomainError;
use kudicall_domain::notification::{DeviceToken, Platform, PushPayload, PushSender};

pub use apns::{ApnsCredentials, ApnsEnvironment, ApnsVoipSender};
pub use fcm::{FcmPushSender, FirebaseServiceAccount};

/// Routes registered device tokens through their platform's push provider.
///
/// Routing uses [`DeviceToken::platform`] exclusively; provider-token text is
/// opaque and is never inspected to guess a transport.
pub struct PlatformPushSender {
    fcm: FcmPushSender,
    apns: ApnsVoipSender,
}

impl PlatformPushSender {
    /// Combine configured FCM and APNs senders into one domain-port adapter.
    pub fn new(fcm: FcmPushSender, apns: ApnsVoipSender) -> Self {
        Self { fcm, apns }
    }
}

#[async_trait::async_trait]
impl PushSender for PlatformPushSender {
    async fn send(&self, token: &DeviceToken, payload: &PushPayload) -> Result<(), DomainError> {
        match token.platform {
            Platform::Ios => self.apns.send(token, payload).await,
            Platform::Android | Platform::Web => self.fcm.send(token, payload).await,
        }
    }
}

//! The [`PushSender`] port and its [`PushPayload`]: sending a push
//! notification to a single device.

use std::collections::BTreeMap;

use crate::error::DomainError;
use crate::notification::entity::device_token::DeviceToken;

/// The content of one push notification. A plain value, not
/// `serde_json::Value` — keeps this port's signature domain-only, no
/// `serde_json` dependency implied at the boundary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushPayload {
    /// The notification title.
    pub title: String,
    /// The notification body.
    pub body: String,
    /// Opaque key/value data delivered alongside the notification.
    pub data: BTreeMap<String, String>,
}

/// Sends a push notification to one device.
///
/// The adapter receives the device platform alongside its provider token so
/// it can route delivery through the appropriate push transport.
#[async_trait::async_trait]
pub trait PushSender: Send + Sync {
    /// Send `payload` to `token`, routing according to the device platform.
    async fn send(&self, token: &DeviceToken, payload: &PushPayload) -> Result<(), DomainError>;
}

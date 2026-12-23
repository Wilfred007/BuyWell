//! Signature verification and provider-neutral LiveKit webhook events.

use crate::error::DomainError;

/// Provider-neutral webhook event used by the application layer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LiveKitWebhookEvent {
    /// Stable LiveKit event name.
    pub kind: String,
    /// Room name, when this event belongs to a room.
    pub room_name: Option<String>,
    /// Participant identity, when this is a participant event.
    pub participant_identity: Option<String>,
}

/// Verifies a raw signed LiveKit webhook before parsing it.
pub trait LiveKitWebhookVerifier: Send + Sync {
    /// Verify `authorization` against the exact raw body.
    fn verify(
        &self,
        raw_body: &[u8],
        authorization: Option<&str>,
    ) -> Result<LiveKitWebhookEvent, DomainError>;
}

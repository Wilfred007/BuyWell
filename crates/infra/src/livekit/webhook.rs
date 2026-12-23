//! LiveKit's signed-webhook verifier adapted to a provider-neutral event.
use kudicall_domain::calls::port::{LiveKitWebhookEvent, LiveKitWebhookVerifier};
use kudicall_domain::DomainError;
use livekit_api::{access_token::TokenVerifier, webhooks::WebhookReceiver};

/// Verifies LiveKit's body-bound HS256 webhook JWT.
pub struct LiveKitSignedWebhookVerifier {
    api_key: String,
    api_secret: String,
}
impl LiveKitSignedWebhookVerifier {
    /// Build from validated credentials.
    pub fn new(api_key: String, api_secret: String) -> Self {
        Self {
            api_key,
            api_secret,
        }
    }
}
impl LiveKitWebhookVerifier for LiveKitSignedWebhookVerifier {
    fn verify(
        &self,
        body: &[u8],
        authorization: Option<&str>,
    ) -> Result<LiveKitWebhookEvent, DomainError> {
        let body = std::str::from_utf8(body).map_err(|_| DomainError::InvalidLiveKitWebhook)?;
        let raw = authorization
            .ok_or(DomainError::InvalidLiveKitWebhook)?
            .trim();
        let token = raw.strip_prefix("Bearer ").unwrap_or(raw).trim();
        let event =
            WebhookReceiver::new(TokenVerifier::with_api_key(&self.api_key, &self.api_secret))
                .receive(body, token)
                .map_err(|_| DomainError::InvalidLiveKitWebhook)?;
        Ok(LiveKitWebhookEvent {
            kind: event.event,
            room_name: event.room.map(|v| v.name),
            participant_identity: event.participant.map(|v| v.identity),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;
    use livekit_api::access_token::AccessToken;
    use sha2::{Digest, Sha256};

    const KEY: &str = "test-key";
    const SECRET: &str = "test-secret-long-enough-for-hs256";
    const BODY: &str = r#"{"event":"participant_joined","room":{"name":"offline-1"},"participant":{"identity":"sip_gateway"}}"#;

    fn signed(body: &str) -> String {
        let digest = Sha256::digest(body.as_bytes());
        let encoded = base64::engine::general_purpose::STANDARD.encode(digest);
        AccessToken::with_api_key(KEY, SECRET)
            .with_sha256(&encoded)
            .to_jwt()
            .expect("test webhook token")
    }

    #[test]
    fn verifies_signature_and_maps_only_provider_neutral_fields() {
        let verifier = LiveKitSignedWebhookVerifier::new(KEY.to_string(), SECRET.to_string());
        let event = verifier
            .verify(BODY.as_bytes(), Some(&format!("Bearer {}", signed(BODY))))
            .expect("valid signed webhook");
        assert_eq!(event.kind, "participant_joined");
        assert_eq!(event.room_name.as_deref(), Some("offline-1"));
        assert_eq!(event.participant_identity.as_deref(), Some("sip_gateway"));
    }

    #[test]
    fn rejects_a_valid_token_when_the_body_was_changed() {
        let verifier = LiveKitSignedWebhookVerifier::new(KEY.to_string(), SECRET.to_string());
        let token = signed(BODY);
        assert_eq!(
            verifier.verify(b"{}", Some(&token)),
            Err(DomainError::InvalidLiveKitWebhook)
        );
    }

    #[test]
    fn rejects_missing_authorization() {
        let verifier = LiveKitSignedWebhookVerifier::new(KEY.to_string(), SECRET.to_string());
        assert_eq!(
            verifier.verify(BODY.as_bytes(), None),
            Err(DomainError::InvalidLiveKitWebhook)
        );
    }
}

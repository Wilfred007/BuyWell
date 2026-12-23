//! Validated LiveKit connection configuration and the underlying
//! `RoomClient` used for Twirp-based server API calls (room creation, SIP
//! dial-out — wired up by later calls-infra tasks).

use livekit_api::services::room::RoomClient;

/// The client-facing server URL was not a LiveKit `ws://`/`wss://` address.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("livekit server url must start with ws:// or wss://, got {0:?}")]
pub struct InvalidServerUrl(String);

/// Validated LiveKit deployment configuration: one server, one API key/secret
/// pair. Never reads an environment variable or supplies a default secret —
/// the caller (composition root) is responsible for sourcing real
/// credentials and failing boot if they are missing.
#[derive(Clone)]
pub struct LiveKitClient {
    /// The client-facing `ws(s)://` URL, exactly as configured.
    ws_url: String,
    api_key: String,
    api_secret: String,
}

impl std::fmt::Debug for LiveKitClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveKitClient")
            .field("ws_url", &self.ws_url)
            .field("api_key", &self.api_key)
            .field("api_secret", &"<redacted>")
            .finish()
    }
}

impl LiveKitClient {
    /// Validate and construct a client. Rejects a server URL that is not a
    /// `ws://`/`wss://` address — LiveKit clients and the SDKs that consume
    /// [`Self::server_url`] expect the websocket scheme, not `http(s)://`.
    pub fn new(
        server_url: impl Into<String>,
        api_key: impl Into<String>,
        api_secret: impl Into<String>,
    ) -> Result<Self, InvalidServerUrl> {
        let ws_url = server_url.into();
        if !ws_url.starts_with("ws://") && !ws_url.starts_with("wss://") {
            return Err(InvalidServerUrl(ws_url));
        }
        Ok(Self {
            ws_url,
            api_key: api_key.into(),
            api_secret: api_secret.into(),
        })
    }

    /// The client-facing `ws(s)://` URL, as clients use to connect to the
    /// SFU. This is what a `SfuProvider::server_url` implementation should
    /// return — never the Twirp/REST form.
    pub fn server_url(&self) -> &str {
        &self.ws_url
    }

    /// The `http(s)://` form of the server URL, for Twirp/REST calls
    /// (`RoomClient`, SIP dial-out). Deliberately distinct from
    /// [`Self::server_url`]: LiveKit's server APIs speak HTTP even though
    /// clients connect over a websocket.
    pub fn http_url(&self) -> String {
        if let Some(rest) = self.ws_url.strip_prefix("wss://") {
            format!("https://{rest}")
        } else if let Some(rest) = self.ws_url.strip_prefix("ws://") {
            format!("http://{rest}")
        } else {
            unreachable!("constructor validated the ws(s):// prefix")
        }
    }

    /// A `RoomClient` for server-side Twirp calls (room admin, SIP), built
    /// fresh from this client's validated credentials.
    pub fn room_client(&self) -> RoomClient {
        RoomClient::with_api_key(&self.http_url(), &self.api_key, &self.api_secret)
    }

    /// The configured API key, for callers (e.g. a token issuer) that need
    /// it alongside the secret.
    pub fn api_key(&self) -> &str {
        &self.api_key
    }

    /// The configured API secret.
    pub fn api_secret(&self) -> &str {
        &self.api_secret
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_a_non_websocket_server_url() {
        let err = LiveKitClient::new("https://example.livekit.cloud", "k", "s").unwrap_err();
        assert_eq!(
            err,
            InvalidServerUrl("https://example.livekit.cloud".to_string())
        );
    }

    #[test]
    fn accepts_wss_and_preserves_it_as_server_url() {
        let client = LiveKitClient::new("wss://example.livekit.cloud", "k", "s").unwrap();
        assert_eq!(client.server_url(), "wss://example.livekit.cloud");
    }

    #[test]
    fn derives_https_from_wss() {
        let client = LiveKitClient::new("wss://example.livekit.cloud", "k", "s").unwrap();
        assert_eq!(client.http_url(), "https://example.livekit.cloud");
    }

    #[test]
    fn derives_http_from_ws() {
        let client = LiveKitClient::new("ws://localhost:7880", "k", "s").unwrap();
        assert_eq!(client.http_url(), "http://localhost:7880");
    }
}

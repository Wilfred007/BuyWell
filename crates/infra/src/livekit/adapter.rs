//! `LiveKitSfuProvider`: the production [`SfuProvider`] adapter. Composes
//! [`LiveKitClient`]/[`RoomTokenIssuer`] (room-join tokens, already built)
//! with room creation and SIP dial-out (this module).

use async_trait::async_trait;
use kudicall_domain::calls::port::SfuProvider;
use kudicall_domain::error::DomainError;
use livekit_api::services::room::CreateRoomOptions;

use super::client::LiveKitClient;
use super::sip::{self, SipTrunkMap};
use super::token::RoomTokenIssuer;

/// The production `SfuProvider`. `dial_out_pstn` dials into whatever `room`
/// the caller supplies (the call's own `channel_id`, per the app-layer call
/// sites) rather than creating a separate legacy-style `direct_call_*` room:
/// the port only takes one room parameter and exposes no delete/end-room
/// method, so there is nowhere for a second room's lifecycle to be owned.
/// Room-lifecycle parity beyond what this port already supports needs a
/// domain/app amendment, not something this adapter can invent unilaterally.
pub struct LiveKitSfuProvider {
    client: LiveKitClient,
    token_issuer: RoomTokenIssuer,
    trunks: SipTrunkMap,
    http: reqwest::Client,
}

impl LiveKitSfuProvider {
    /// Build the adapter from already-validated collaborators.
    pub fn new(client: LiveKitClient, token_issuer: RoomTokenIssuer, trunks: SipTrunkMap) -> Self {
        Self {
            client,
            token_issuer,
            trunks,
            http: reqwest::Client::new(),
        }
    }
}

#[async_trait]
impl SfuProvider for LiveKitSfuProvider {
    async fn mint_room_token(&self, identity: &str, room: &str) -> Result<String, DomainError> {
        self.token_issuer.mint(identity, room)
    }

    fn server_url(&self) -> String {
        self.client.server_url().to_string()
    }

    async fn dial_out_pstn(
        &self,
        room: &str,
        phone_number: &str,
        sim: &str,
    ) -> Result<String, DomainError> {
        // Fail fast on an unconfigured sim before any network call.
        let route = self
            .trunks
            .route(sim)
            .map_err(|e| DomainError::Storage(e.to_string()))?;

        // LiveKit's CreateRoom is get-or-create by name, so this is safe to
        // call unconditionally whether or not the call's own room already
        // exists from an earlier WebRTC join.
        self.client
            .room_client()
            .create_room(room, CreateRoomOptions::default())
            .await
            .map_err(|e| DomainError::Storage(format!("livekit create_room failed: {e}")))?;

        sip::dial_out(
            &sip::TwirpAuth {
                http: &self.http,
                base_url: &self.client.http_url(),
                api_key: self.client.api_key(),
                api_secret: self.client.api_secret(),
            },
            sim,
            route,
            room,
            phone_number,
        )
        .await?;

        Ok(room.to_string())
    }

    async fn end_room(&self, room: &str) -> Result<(), DomainError> {
        self.client
            .room_client()
            .delete_room(room)
            .await
            .map_err(|error| DomainError::Storage(format!("livekit delete_room failed: {error}")))
    }
}

#[cfg(test)]
mod tests {
    use super::super::sip::SipTrunkRoute;
    use super::super::token::RoomTokenIssuerConfig;
    use super::*;
    use std::time::Duration;
    use wiremock::matchers::{header_exists, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const TEST_API_KEY: &str = "test-api-key";
    const TEST_API_SECRET: &str = "test-api-secret-not-a-real-credential";

    fn trunks() -> SipTrunkMap {
        let routes = (1..=8).map(|n| {
            (
                format!("sim{n}"),
                SipTrunkRoute {
                    trunk_id: format!("trunk-{n}"),
                    from_number: Some(format!("+234555000{n}")),
                },
            )
        });
        SipTrunkMap::new(routes).unwrap()
    }

    fn provider(server_uri: &str) -> LiveKitSfuProvider {
        // The client validates a ws(s):// server url, but Twirp calls need
        // http(s)://; MockServer only speaks plain http, so build the client
        // with the ws:// form derived from the mock's host, matching how
        // `LiveKitClient::http_url` reverses the substitution in production.
        let host = server_uri
            .strip_prefix("http://")
            .expect("wiremock always serves http://");
        let client = LiveKitClient::new(format!("ws://{host}"), TEST_API_KEY, TEST_API_SECRET)
            .expect("valid ws:// url");
        let token_issuer = RoomTokenIssuer::new(
            RoomTokenIssuerConfig::new(TEST_API_KEY, TEST_API_SECRET, Duration::from_secs(60))
                .unwrap(),
        );
        LiveKitSfuProvider::new(client, token_issuer, trunks())
    }

    /// A minimal, validly-encoded `CreateRoomResponse` (an empty `proto::Room`
    /// still round-trips through prost — every field has a zero value).
    fn room_service_success_body() -> Vec<u8> {
        use prost::Message;
        livekit_protocol::Room::default().encode_to_vec()
    }

    async fn mount_room_service_ok(server: &MockServer) {
        Mock::given(method("POST"))
            .and(path("/twirp/livekit.RoomService/CreateRoom"))
            .and(header_exists("Authorization"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_bytes(room_service_success_body())
                    .insert_header("content-type", "application/protobuf"),
            )
            .mount(server)
            .await;
    }

    #[tokio::test]
    async fn dial_out_pstn_returns_the_room_it_was_given() {
        let server = MockServer::start().await;
        mount_room_service_ok(&server).await;
        Mock::given(method("POST"))
            .and(path("/twirp/livekit.SIP/CreateSIPParticipant"))
            .and(header_exists("Authorization"))
            .respond_with(ResponseTemplate::new(200).set_body_string("{}"))
            .mount(&server)
            .await;

        let provider = provider(&server.uri());
        let room = provider
            .dial_out_pstn("channel-abc", "+2348000000000", "sim3")
            .await
            .unwrap();

        assert_eq!(room, "channel-abc");
    }

    #[tokio::test]
    async fn dial_out_pstn_succeeds_even_with_a_malformed_sip_success_body() {
        let server = MockServer::start().await;
        mount_room_service_ok(&server).await;
        Mock::given(method("POST"))
            .and(path("/twirp/livekit.SIP/CreateSIPParticipant"))
            .respond_with(ResponseTemplate::new(200).set_body_string("not json at all"))
            .mount(&server)
            .await;

        let provider = provider(&server.uri());
        let room = provider
            .dial_out_pstn("channel-abc", "+2348000000000", "sim1")
            .await
            .unwrap();

        assert_eq!(room, "channel-abc");
    }

    #[tokio::test]
    async fn all_eight_sims_dial_through_their_own_configured_trunk() {
        let server = MockServer::start().await;
        mount_room_service_ok(&server).await;

        for n in 1..=8 {
            let expected_trunk = format!("trunk-{n}");
            Mock::given(method("POST"))
                .and(path("/twirp/livekit.SIP/CreateSIPParticipant"))
                .and(wiremock::matchers::body_partial_json(serde_json::json!({
                    "sip_trunk_id": expected_trunk,
                })))
                .respond_with(ResponseTemplate::new(200))
                .mount(&server)
                .await;
        }

        let provider = provider(&server.uri());
        for n in 1..=8 {
            let sim = format!("sim{n}");
            provider
                .dial_out_pstn("channel-abc", "+2348000000000", &sim)
                .await
                .unwrap_or_else(|e| panic!("sim {sim} should dial through its own trunk: {e}"));
        }
    }

    #[tokio::test]
    async fn an_unconfigured_sim_fails_before_any_http_request() {
        let server = MockServer::start().await;
        // No mocks registered at all — any request would panic wiremock's
        // "no matching mock" default in strict mode, or simply prove a
        // request was never sent if we assert zero received requests.
        let provider = provider(&server.uri());

        let err = provider
            .dial_out_pstn("channel-abc", "+2348000000000", "sim9")
            .await
            .unwrap_err();

        assert!(matches!(err, DomainError::Storage(_)));
        assert_eq!(server.received_requests().await.unwrap().len(), 0);
    }

    #[tokio::test]
    async fn a_sip_provider_4xx_is_a_storage_error_without_leaking_the_body() {
        let server = MockServer::start().await;
        mount_room_service_ok(&server).await;
        Mock::given(method("POST"))
            .and(path("/twirp/livekit.SIP/CreateSIPParticipant"))
            .respond_with(ResponseTemplate::new(400).set_body_string(
                "{\"code\":\"invalid_argument\",\"msg\":\"bad sip_call_to +2348000000000\"}",
            ))
            .mount(&server)
            .await;

        let provider = provider(&server.uri());
        let err = provider
            .dial_out_pstn("channel-abc", "+2348000000000", "sim1")
            .await
            .unwrap_err();

        let DomainError::Storage(message) = err else {
            panic!("expected a Storage error");
        };
        assert!(message.contains("400"));
        assert!(!message.contains("+2348000000000"));
    }

    #[tokio::test]
    async fn a_sip_provider_5xx_is_a_storage_error() {
        let server = MockServer::start().await;
        mount_room_service_ok(&server).await;
        Mock::given(method("POST"))
            .and(path("/twirp/livekit.SIP/CreateSIPParticipant"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;

        let provider = provider(&server.uri());
        let err = provider
            .dial_out_pstn("channel-abc", "+2348000000000", "sim1")
            .await
            .unwrap_err();

        assert!(matches!(err, DomainError::Storage(_)));
    }

    #[tokio::test]
    async fn a_create_room_failure_is_a_storage_error_and_never_dials() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/twirp/livekit.RoomService/CreateRoom"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&server)
            .await;
        // No SIP mock registered: if the adapter dialed anyway despite the
        // room failure, wiremock would have nothing to answer with.

        let provider = provider(&server.uri());
        let err = provider
            .dial_out_pstn("channel-abc", "+2348000000000", "sim1")
            .await
            .unwrap_err();

        assert!(matches!(err, DomainError::Storage(_)));
    }
}

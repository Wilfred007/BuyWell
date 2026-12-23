//! SIM-to-trunk routing and the `CreateSIPParticipant` Twirp call.
//!
//! `livekit-api` 0.2.0 has no typed SIP service (only `RoomService` is
//! covered), so this dials out with a hand-rolled JSON-over-Twirp request —
//! Twirp accepts JSON as well as protobuf, and this mirrors what the legacy
//! crate already does successfully against the same LiveKit deployment.

use kudicall_domain::error::DomainError;
use livekit_api::access_token::{AccessToken, VideoGrants};
use serde::Serialize;
use std::collections::BTreeMap;

/// The client and credentials needed to authenticate a Twirp call against
/// LiveKit — grouped so [`dial_out`] takes one bundle instead of four
/// separately-threaded parameters.
pub(super) struct TwirpAuth<'a> {
    /// The shared HTTP client.
    pub(super) http: &'a reqwest::Client,
    /// The LiveKit server's `http(s)://` base URL (Twirp, not `ws(s)://`).
    pub(super) base_url: &'a str,
    /// The LiveKit API key.
    pub(super) api_key: &'a str,
    /// The LiveKit API secret.
    pub(super) api_secret: &'a str,
}

/// One SIM's outbound routing: which LiveKit SIP trunk to dial through, and
/// the caller-ID number to present, if configured.
#[derive(Debug, Clone)]
pub struct SipTrunkRoute {
    /// The LiveKit SIP trunk id (`SK_SIMn_OUTBOUND_TRUNK_ID` / the shared
    /// `SK_OUTBOUND_TRUNK_ID` fallback, resolved by the composition root —
    /// this type just holds the already-resolved id).
    pub trunk_id: String,
    /// The caller-ID number to present (`MTN_SIMn_NUMBER`), if configured.
    pub from_number: Option<String>,
}

/// A `SipTrunkMap` was constructed with no routes at all.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("sip trunk map must have at least one configured sim")]
pub struct EmptySipTrunkMap;

/// A route was configured with an empty trunk id.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("sip trunk id for sim {0:?} must not be empty")]
pub struct EmptyTrunkId(pub String);

/// The requested sim has no configured trunk. Dial-out must fail with this
/// before any HTTP request, not after LiveKit rejects an empty trunk id.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
#[error("no sip trunk configured for sim {0:?}")]
pub struct UnconfiguredSim(pub String);

/// Validated sim-identifier -> trunk routing table (`sim1`..`sim8` in
/// production, per the legacy PSTN fallback naming this replaces).
#[derive(Debug, Clone)]
pub struct SipTrunkMap {
    routes: BTreeMap<String, SipTrunkRoute>,
}

impl SipTrunkMap {
    /// Validate and construct a routing table. Rejects an empty map and any
    /// route with an empty trunk id — both would otherwise surface as a
    /// confusing LiveKit 4xx instead of a fail-fast configuration error.
    pub fn new(
        routes: impl IntoIterator<Item = (String, SipTrunkRoute)>,
    ) -> Result<Self, SipTrunkMapError> {
        let routes: BTreeMap<String, SipTrunkRoute> = routes.into_iter().collect();
        if routes.is_empty() {
            return Err(SipTrunkMapError::Empty(EmptySipTrunkMap));
        }
        for (sim, route) in &routes {
            if route.trunk_id.is_empty() {
                return Err(SipTrunkMapError::EmptyTrunkId(EmptyTrunkId(sim.clone())));
            }
        }
        Ok(Self { routes })
    }

    /// Look up the configured route for `sim`, failing before any network
    /// call if it is not configured.
    pub fn route(&self, sim: &str) -> Result<&SipTrunkRoute, UnconfiguredSim> {
        self.routes
            .get(sim)
            .ok_or_else(|| UnconfiguredSim(sim.to_string()))
    }
}

/// Why constructing a [`SipTrunkMap`] failed.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SipTrunkMapError {
    /// No sims were configured at all.
    #[error(transparent)]
    Empty(#[from] EmptySipTrunkMap),
    /// One route had an empty trunk id.
    #[error(transparent)]
    EmptyTrunkId(#[from] EmptyTrunkId),
}

/// The exact wire shape legacy already sends `livekit.SIP/CreateSIPParticipant`
/// (`direct_call_service.rs`) — kept field-for-field so this dial-out behaves
/// identically against the same LiveKit deployment.
#[derive(Serialize)]
struct CreateSipParticipantRequest<'a> {
    sip_trunk_id: &'a str,
    sip_call_to: &'a str,
    room_name: &'a str,
    participant_identity: &'a str,
    participant_name: String,
    play_dialtone: bool,
    wait_until_answered: bool,
    krisp_enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    sip_number: Option<&'a str>,
}

/// Dial `phone_number` into `room` via the SIP trunk in `route`.
///
/// Success is determined solely by HTTP status — the response body is not
/// parsed, matching legacy's behavior and making this robust to any
/// LiveKit-side response shape on success.
///
/// # Errors
///
/// Never includes the phone number, the minted JWT, or the API secret in an
/// error message — only a safe status/category summary.
pub(super) async fn dial_out(
    twirp: &TwirpAuth<'_>,
    sim: &str,
    route: &SipTrunkRoute,
    room: &str,
    phone_number: &str,
) -> Result<(), DomainError> {
    let TwirpAuth {
        http,
        base_url: twirp_base_url,
        api_key,
        api_secret,
    } = twirp;
    let jwt = AccessToken::with_api_key(api_key, api_secret)
        .with_grants(VideoGrants {
            room_admin: true,
            ..Default::default()
        })
        .to_jwt()
        .map_err(|e| DomainError::Storage(format!("failed to mint livekit sip auth token: {e}")))?;

    let sim_label = sim.to_uppercase();
    let body = CreateSipParticipantRequest {
        sip_trunk_id: &route.trunk_id,
        sip_call_to: phone_number,
        room_name: room,
        participant_identity: "sip_gateway",
        participant_name: format!("SIP Gateway ({sim_label})"),
        play_dialtone: true,
        wait_until_answered: false,
        krisp_enabled: true,
        sip_number: route.from_number.as_deref(),
    };

    let url = format!(
        "{}/twirp/livekit.SIP/CreateSIPParticipant",
        twirp_base_url.trim_end_matches('/')
    );

    let response = http
        .post(&url)
        .header("Authorization", format!("Bearer {jwt}"))
        .header("Content-Type", "application/json")
        .json(&body)
        .send()
        .await
        .map_err(|e| {
            DomainError::Storage(if e.is_timeout() {
                "livekit sip dial-out timed out".to_string()
            } else {
                "livekit sip dial-out request failed".to_string()
            })
        })?;

    if !response.status().is_success() {
        let status = response.status();
        return Err(DomainError::Storage(format!(
            "livekit sip dial-out failed with status {status}"
        )));
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use livekit_api::access_token::TokenVerifier;
    use std::time::Duration;
    use wiremock::matchers::{header_exists, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    const TEST_API_KEY: &str = "test-api-key";
    const TEST_API_SECRET: &str = "test-api-secret-not-a-real-credential";

    fn route(trunk_id: &str) -> SipTrunkRoute {
        SipTrunkRoute {
            trunk_id: trunk_id.to_string(),
            from_number: None,
        }
    }

    #[test]
    fn rejects_an_empty_trunk_map() {
        let err = SipTrunkMap::new(std::iter::empty()).unwrap_err();
        assert_eq!(err, SipTrunkMapError::Empty(EmptySipTrunkMap));
    }

    #[test]
    fn rejects_a_route_with_an_empty_trunk_id() {
        let err = SipTrunkMap::new([("sim1".to_string(), route(""))]).unwrap_err();
        assert_eq!(
            err,
            SipTrunkMapError::EmptyTrunkId(EmptyTrunkId("sim1".to_string()))
        );
    }

    #[test]
    fn accepts_all_eight_sims_and_resolves_each_route() {
        let routes = (1..=8).map(|n| (format!("sim{n}"), route(&format!("trunk-{n}"))));
        let map = SipTrunkMap::new(routes).unwrap();

        for n in 1..=8 {
            let sim = format!("sim{n}");
            assert_eq!(map.route(&sim).unwrap().trunk_id, format!("trunk-{n}"));
        }
    }

    #[test]
    fn fails_fast_on_an_unconfigured_sim_before_any_network_call() {
        let map = SipTrunkMap::new([("sim1".to_string(), route("trunk-1"))]).unwrap();

        let err = map.route("sim9").unwrap_err();
        assert_eq!(err, UnconfiguredSim("sim9".to_string()));
    }

    #[tokio::test]
    async fn dial_out_authorizes_with_a_room_admin_scoped_token() {
        let server = MockServer::start().await;
        let mut received_auth = None;
        Mock::given(method("POST"))
            .and(path("/twirp/livekit.SIP/CreateSIPParticipant"))
            .and(header_exists("Authorization"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&server)
            .await;

        dial_out(
            &TwirpAuth {
                http: &reqwest::Client::new(),
                base_url: &server.uri(),
                api_key: TEST_API_KEY,
                api_secret: TEST_API_SECRET,
            },
            "sim1",
            &route("trunk-1"),
            "channel-abc",
            "+2348000000000",
        )
        .await
        .unwrap();

        for request in server.received_requests().await.unwrap() {
            received_auth = request.headers.get("authorization").map(|v| {
                v.to_str()
                    .unwrap()
                    .trim_start_matches("Bearer ")
                    .to_string()
            });
        }
        let token = received_auth.expect("a request with an Authorization header was sent");

        let claims = TokenVerifier::with_api_key(TEST_API_KEY, TEST_API_SECRET)
            .verify(&token)
            .expect("token must verify against the configured key/secret");
        assert!(claims.video.room_admin);
        assert!(!claims.video.room_join);
    }

    #[tokio::test]
    async fn a_timed_out_request_is_a_storage_error_naming_the_timeout() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/twirp/livekit.SIP/CreateSIPParticipant"))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_millis(300)))
            .mount(&server)
            .await;
        let short_timeout_client = reqwest::Client::builder()
            .timeout(Duration::from_millis(50))
            .build()
            .unwrap();

        let err = dial_out(
            &TwirpAuth {
                http: &short_timeout_client,
                base_url: &server.uri(),
                api_key: TEST_API_KEY,
                api_secret: TEST_API_SECRET,
            },
            "sim1",
            &route("trunk-1"),
            "channel-abc",
            "+2348000000000",
        )
        .await
        .unwrap_err();

        let DomainError::Storage(message) = err else {
            panic!("expected a Storage error");
        };
        assert!(message.contains("timed out"));
    }
}

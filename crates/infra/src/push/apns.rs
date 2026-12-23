//! APNs VoIP delivery for native iOS incoming-call presentation.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use chrono::Utc;
use jsonwebtoken::{encode, Algorithm, EncodingKey, Header};
use kudicall_domain::error::DomainError;
use kudicall_domain::notification::{DeviceToken, Platform, PushPayload, PushSender};
use serde::{Deserialize, Serialize};

const APNS_PRODUCTION_URL: &str = "https://api.push.apple.com";
const APNS_SANDBOX_URL: &str = "https://api.development.push.apple.com";
const JWT_REFRESH_AFTER: Duration = Duration::from_secs(50 * 60);
const VOIP_EXPIRATION: chrono::Duration = chrono::Duration::seconds(30);

/// Apple provider credentials supplied by the composition root.
///
/// `private_key` is the in-memory contents of Apple's PKCS#8 `.p8` file. The
/// adapter never reads credentials from an environment variable or a file.
#[derive(Clone)]
pub struct ApnsCredentials {
    /// The Apple provider key identifier (`kid`).
    pub key_id: String,
    /// The Apple developer team identifier (`iss`).
    pub team_id: String,
    /// The application bundle identifier, without the `.voip` suffix.
    pub bundle_id: String,
    /// The PEM-encoded P-256 private key contents.
    pub private_key: String,
}

/// The explicitly configured APNs delivery environment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApnsEnvironment {
    /// Apple's development endpoint for sandbox-issued tokens.
    Sandbox,
    /// Apple's production endpoint for TestFlight and App Store tokens.
    Production,
}

impl ApnsEnvironment {
    fn base_url(self) -> &'static str {
        match self {
            Self::Sandbox => APNS_SANDBOX_URL,
            Self::Production => APNS_PRODUCTION_URL,
        }
    }
}

#[derive(Serialize)]
struct ApnsJwtClaims<'a> {
    iss: &'a str,
    iat: i64,
}

#[derive(Serialize)]
struct ApnsPayload<'a> {
    aps: ApnsAps,
    #[serde(flatten)]
    data: &'a BTreeMap<String, String>,
}

#[derive(Serialize)]
struct ApnsAps {
    #[serde(rename = "content-available")]
    content_available: u8,
}

#[derive(Deserialize)]
struct ApnsErrorResponse {
    reason: Option<String>,
}

struct CachedJwt {
    token: String,
    refresh_at: Instant,
}

/// Sends short-lived, data-only VoIP pushes to APNs over HTTP/2.
pub struct ApnsVoipSender {
    http: reqwest::Client,
    key_id: String,
    team_id: String,
    topic: String,
    encoding_key: EncodingKey,
    base_url: String,
    cached_jwt: Mutex<Option<CachedJwt>>,
}

impl ApnsVoipSender {
    /// Build an APNs sender from injected credentials and an explicit Apple
    /// environment.
    ///
    /// The request timeout is also injected so the caller owns the delivery
    /// latency budget. Invalid credential fields or an invalid PKCS#8 P-256
    /// key fail construction before any push can be attempted.
    pub fn new(
        credentials: ApnsCredentials,
        environment: ApnsEnvironment,
        request_timeout: Duration,
    ) -> Result<Self, DomainError> {
        Self::with_base_url(credentials, environment.base_url(), request_timeout)
    }

    fn with_base_url(
        credentials: ApnsCredentials,
        base_url: &str,
        request_timeout: Duration,
    ) -> Result<Self, DomainError> {
        if credentials.key_id.trim().is_empty()
            || credentials.team_id.trim().is_empty()
            || credentials.bundle_id.trim().is_empty()
        {
            return Err(DomainError::PushDeliveryFailed(
                "APNs credential identifiers must not be empty".to_string(),
            ));
        }
        let encoding_key =
            EncodingKey::from_ec_pem(credentials.private_key.as_bytes()).map_err(|_| {
                DomainError::PushDeliveryFailed(
                    "APNs private key must be a valid PKCS#8 P-256 PEM key".to_string(),
                )
            })?;
        let http = reqwest::Client::builder()
            .http2_prior_knowledge()
            .timeout(request_timeout)
            .build()
            .map_err(|_| {
                DomainError::PushDeliveryFailed("failed to build APNs HTTP client".to_string())
            })?;

        Ok(Self {
            http,
            key_id: credentials.key_id,
            team_id: credentials.team_id,
            topic: format!("{}.voip", credentials.bundle_id),
            encoding_key,
            base_url: base_url.to_string(),
            cached_jwt: Mutex::new(None),
        })
    }

    fn provider_jwt(&self) -> Result<String, DomainError> {
        let mut cached = self.cached_jwt.lock().map_err(|_| {
            DomainError::PushDeliveryFailed("APNs JWT cache is unavailable".to_string())
        })?;
        if let Some(jwt) = cached.as_ref() {
            if jwt.refresh_at > Instant::now() {
                return Ok(jwt.token.clone());
            }
        }

        let mut header = Header::new(Algorithm::ES256);
        header.kid = Some(self.key_id.clone());
        let token = encode(
            &header,
            &ApnsJwtClaims {
                iss: &self.team_id,
                iat: Utc::now().timestamp(),
            },
            &self.encoding_key,
        )
        .map_err(|_| DomainError::PushDeliveryFailed("APNs JWT signing failed".to_string()))?;
        *cached = Some(CachedJwt {
            token: token.clone(),
            refresh_at: Instant::now() + JWT_REFRESH_AFTER,
        });
        Ok(token)
    }

    fn validate_token(token: &str) -> Result<(), DomainError> {
        if token.len() != 64 || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(DomainError::InvalidPushToken);
        }
        Ok(())
    }

    async fn send_voip(
        &self,
        token: &DeviceToken,
        payload: &PushPayload,
    ) -> Result<(), DomainError> {
        Self::validate_token(token.token.as_str())?;
        if !payload.data.contains_key("channel_id") || !payload.data.contains_key("caller_id") {
            return Err(DomainError::PushDeliveryFailed(
                "APNs VoIP delivery requires incoming-call data".to_string(),
            ));
        }

        let mut data = payload.data.clone();
        data.insert("type".to_string(), "INCOMING_CALL".to_string());
        data.insert("title".to_string(), payload.title.clone());
        data.insert("body".to_string(), payload.body.clone());
        data.insert("native_call_ui".to_string(), "true".to_string());
        let expiration = (Utc::now() + VOIP_EXPIRATION).timestamp().to_string();
        let jwt = self.provider_jwt()?;
        let url = format!("{}/3/device/{}", self.base_url, token.token.as_str());
        let response = self
            .http
            .post(url)
            .bearer_auth(jwt)
            .header("apns-topic", &self.topic)
            .header("apns-push-type", "voip")
            .header("apns-priority", "10")
            .header("apns-expiration", expiration)
            .json(&ApnsPayload {
                aps: ApnsAps {
                    content_available: 1,
                },
                data: &data,
            })
            .send()
            .await
            .map_err(|error| {
                let message = if error.is_timeout() {
                    "APNs request timed out"
                } else {
                    "APNs request failed"
                };
                DomainError::PushDeliveryFailed(message.to_string())
            })?;

        if response.status().is_success() {
            return Ok(());
        }
        let status = response.status();
        let reason = response
            .json::<ApnsErrorResponse>()
            .await
            .ok()
            .and_then(|body| body.reason);
        let detail = reason
            .map(|reason| format!(" ({reason})"))
            .unwrap_or_default();
        Err(DomainError::PushDeliveryFailed(format!(
            "APNs returned status {status}{detail}"
        )))
    }
}

#[async_trait::async_trait]
impl PushSender for ApnsVoipSender {
    async fn send(&self, token: &DeviceToken, payload: &PushPayload) -> Result<(), DomainError> {
        if token.platform != Platform::Ios {
            return Err(DomainError::PushDeliveryFailed(format!(
                "APNs VoIP cannot deliver to {} device tokens",
                token.platform.as_str()
            )));
        }
        self.send_voip(token, payload).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use base64::Engine;
    use chrono::TimeZone;
    use jsonwebtoken::decode_header;
    use kudicall_common::{DeviceTokenId, UserId};
    use kudicall_domain::notification::{DeviceIdentifier, PushToken};
    use serde::Deserialize;
    use uuid::Uuid;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[derive(Deserialize)]
    struct TestClaims {
        iss: String,
        iat: i64,
    }

    fn generate_test_ec_key() -> String {
        let output = std::process::Command::new("openssl")
            .args([
                "genpkey",
                "-algorithm",
                "EC",
                "-pkeyopt",
                "ec_paramgen_curve:P-256",
            ])
            .output()
            .expect("openssl must be on PATH to run this test");
        assert!(output.status.success(), "openssl EC key generation failed");
        String::from_utf8(output.stdout).expect("openssl output is valid UTF-8")
    }

    fn sample_credentials() -> ApnsCredentials {
        ApnsCredentials {
            key_id: format!("TESTKEY{}", Uuid::new_v4().simple()),
            team_id: format!("TESTTEAM{}", Uuid::new_v4().simple()),
            bundle_id: "com.example.kudicall-test".to_string(),
            private_key: generate_test_ec_key(),
        }
    }

    fn voip_token() -> String {
        format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple())
    }

    fn sample_device_token(platform: Platform, raw_token: &str) -> DeviceToken {
        DeviceToken::new(
            DeviceTokenId::generate(),
            UserId::generate(),
            platform,
            PushToken::parse(raw_token).unwrap(),
            DeviceIdentifier::parse("test-ios-device").unwrap(),
            Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
        )
    }

    fn incoming_call_payload() -> PushPayload {
        PushPayload {
            title: "Incoming call".to_string(),
            body: "You have an incoming call".to_string(),
            data: BTreeMap::from([
                ("call_type".to_string(), "voice".to_string()),
                ("caller_id".to_string(), UserId::generate().to_string()),
                ("channel_id".to_string(), "call-room".to_string()),
                ("livekit_token".to_string(), Uuid::new_v4().to_string()),
            ]),
        }
    }

    #[tokio::test]
    async fn sends_voip_headers_data_only_payload_and_reuses_es256_jwt() {
        let server = MockServer::start().await;
        let raw_token = voip_token();
        Mock::given(method("POST"))
            .and(path(format!("/3/device/{raw_token}")))
            .respond_with(ResponseTemplate::new(200))
            .expect(2)
            .mount(&server)
            .await;
        let credentials = sample_credentials();
        let expected_key_id = credentials.key_id.clone();
        let expected_team_id = credentials.team_id.clone();
        let sender =
            ApnsVoipSender::with_base_url(credentials, &server.uri(), Duration::from_secs(1))
                .unwrap();
        let device = sample_device_token(Platform::Ios, &raw_token);
        let payload = incoming_call_payload();
        let before = Utc::now().timestamp();

        sender.send(&device, &payload).await.unwrap();
        sender.send(&device, &payload).await.unwrap();

        let requests = server.received_requests().await.unwrap();
        assert_eq!(requests.len(), 2);
        let first = &requests[0];
        assert_eq!(
            first.headers["apns-topic"],
            "com.example.kudicall-test.voip"
        );
        assert_eq!(first.headers["apns-push-type"], "voip");
        assert_eq!(first.headers["apns-priority"], "10");
        let expiration = first.headers["apns-expiration"]
            .to_str()
            .unwrap()
            .parse::<i64>()
            .unwrap();
        assert!((before + 25..=before + 35).contains(&expiration));

        let body: serde_json::Value = serde_json::from_slice(&first.body).unwrap();
        assert_eq!(body["aps"], serde_json::json!({"content-available": 1}));
        assert!(body["aps"].get("alert").is_none());
        assert!(body["aps"].get("sound").is_none());
        assert_eq!(body["type"], "INCOMING_CALL");
        assert_eq!(body["channel_id"], payload.data["channel_id"]);
        assert_eq!(body["caller_id"], payload.data["caller_id"]);
        assert_eq!(body["livekit_token"], payload.data["livekit_token"]);

        let authorization = first.headers["authorization"].to_str().unwrap();
        assert_eq!(authorization, requests[1].headers["authorization"]);
        let jwt = authorization.strip_prefix("Bearer ").unwrap();
        let header = decode_header(jwt).unwrap();
        assert_eq!(header.alg, Algorithm::ES256);
        assert_eq!(header.kid.as_deref(), Some(expected_key_id.as_str()));
        let encoded_claims = jwt.split('.').nth(1).unwrap();
        let decoded_claims = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .decode(encoded_claims)
            .unwrap();
        let claims: TestClaims = serde_json::from_slice(&decoded_claims).unwrap();
        assert_eq!(claims.iss, expected_team_id);
        assert!((before - 1..=before + 1).contains(&claims.iat));
    }

    #[tokio::test]
    async fn provider_rejection_maps_to_push_delivery_failed() {
        let server = MockServer::start().await;
        let raw_token = voip_token();
        Mock::given(method("POST"))
            .and(path(format!("/3/device/{raw_token}")))
            .respond_with(
                ResponseTemplate::new(400)
                    .set_body_json(serde_json::json!({"reason": "BadDeviceToken"})),
            )
            .expect(1)
            .mount(&server)
            .await;
        let sender = ApnsVoipSender::with_base_url(
            sample_credentials(),
            &server.uri(),
            Duration::from_secs(1),
        )
        .unwrap();

        let error = sender
            .send(
                &sample_device_token(Platform::Ios, &raw_token),
                &incoming_call_payload(),
            )
            .await
            .unwrap_err();
        assert!(
            matches!(error, DomainError::PushDeliveryFailed(message) if message.contains("BadDeviceToken"))
        );
    }

    #[tokio::test]
    async fn request_timeout_maps_without_exposing_device_token() {
        let server = MockServer::start().await;
        let raw_token = voip_token();
        Mock::given(method("POST"))
            .and(path(format!("/3/device/{raw_token}")))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_millis(100)))
            .expect(1)
            .mount(&server)
            .await;
        let sender = ApnsVoipSender::with_base_url(
            sample_credentials(),
            &server.uri(),
            Duration::from_millis(10),
        )
        .unwrap();

        let error = sender
            .send(
                &sample_device_token(Platform::Ios, &raw_token),
                &incoming_call_payload(),
            )
            .await
            .unwrap_err();
        assert!(matches!(
            error,
            DomainError::PushDeliveryFailed(ref message) if message == "APNs request timed out"
        ));
        if let DomainError::PushDeliveryFailed(message) = error {
            assert!(!message.contains(&raw_token));
        }
    }

    #[tokio::test]
    async fn invalid_voip_token_fails_before_network_delivery() {
        let server = MockServer::start().await;
        let sender = ApnsVoipSender::with_base_url(
            sample_credentials(),
            &server.uri(),
            Duration::from_secs(1),
        )
        .unwrap();
        let invalid = sample_device_token(Platform::Ios, "not-a-voip-token");

        let error = sender
            .send(&invalid, &incoming_call_payload())
            .await
            .unwrap_err();
        assert_eq!(error, DomainError::InvalidPushToken);
        assert!(server.received_requests().await.unwrap().is_empty());
    }
}

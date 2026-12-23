//! `FcmPushSender`: delivers push notifications via Firebase Cloud
//! Messaging's HTTP v1 API, authenticated with a Google service account's
//! RS256 JWT-bearer OAuth2 flow. No use case calls this yet (see the
//! `notification` domain module's doc comment) — it exists so a later phase
//! (calls, chat, wallet) can inject it without further server-level
//! plumbing.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use base64::Engine;
use chrono::Utc;
use jsonwebtoken::{encode, Algorithm, EncodingKey, Header};
use kudicall_domain::error::DomainError;
use kudicall_domain::notification::{DeviceToken, PushPayload, PushSender};
use serde::{Deserialize, Serialize};

/// Parsed Google service-account credentials — the JSON Firebase/GCP issues
/// for server-to-server auth. Only the four fields FCM's OAuth2 JWT-bearer
/// flow needs.
#[derive(Debug, Clone, Deserialize)]
pub struct FirebaseServiceAccount {
    /// The Firebase/GCP project this account belongs to — also the FCM
    /// `messages:send` URL's project segment.
    pub project_id: String,
    /// The service account's email — the JWT `iss`/`sub` claim.
    pub client_email: String,
    /// The PEM-encoded RSA private key, JSON-escaped (`\n` for newlines) as
    /// Google issues it.
    pub private_key: String,
    /// The OAuth2 token endpoint — the JWT `aud` claim and the URL this
    /// sender POSTs the signed assertion to.
    pub token_uri: String,
}

impl FirebaseServiceAccount {
    /// Base64-decode and JSON-parse. Called from the server's `Config`
    /// loading path so a malformed value fails boot, not a later request.
    /// The error is a short, secret-free description — never the input.
    pub fn parse_base64(encoded: &str) -> Result<Self, String> {
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .map_err(|e| format!("not valid base64: {e}"))?;
        serde_json::from_slice(&decoded)
            .map_err(|e| format!("not a valid service account JSON: {e}"))
    }
}

#[derive(Serialize)]
struct OAuthJwtClaims<'a> {
    iss: &'a str,
    sub: &'a str,
    aud: &'a str,
    iat: i64,
    exp: i64,
    scope: &'a str,
}

#[derive(Deserialize)]
struct OAuthTokenResponse {
    access_token: String,
    expires_in: i64,
}

#[derive(Serialize)]
struct FcmNotification<'a> {
    title: &'a str,
    body: &'a str,
}

#[derive(Serialize)]
struct FcmMessage<'a> {
    token: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    notification: Option<FcmNotification<'a>>,
    data: &'a std::collections::BTreeMap<String, String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    android: Option<FcmAndroid<'a>>,
}

#[derive(Serialize)]
struct FcmAndroid<'a> {
    priority: &'a str,
}

#[derive(Serialize)]
struct FcmSendRequest<'a> {
    message: FcmMessage<'a>,
}

struct CachedToken {
    token: String,
    expires_at: Instant,
}

/// FCM HTTP v1 push sender.
pub struct FcmPushSender {
    http: reqwest::Client,
    service_account: FirebaseServiceAccount,
    /// FCM API root, e.g. `https://fcm.googleapis.com`. Overridable so tests
    /// can point it at a `wiremock` server.
    fcm_base_url: String,
    cached_token: Mutex<Option<CachedToken>>,
}

impl FcmPushSender {
    /// Build the sender from an HTTP client, parsed service-account
    /// credentials, and the FCM API root.
    pub fn new(
        http: reqwest::Client,
        service_account: FirebaseServiceAccount,
        fcm_base_url: String,
    ) -> Self {
        Self {
            http,
            service_account,
            fcm_base_url,
            cached_token: Mutex::new(None),
        }
    }

    fn jwt_assertion(&self) -> Result<String, DomainError> {
        let now = Utc::now();
        let claims = OAuthJwtClaims {
            iss: &self.service_account.client_email,
            sub: &self.service_account.client_email,
            aud: &self.service_account.token_uri,
            iat: now.timestamp(),
            exp: (now + chrono::Duration::hours(1)).timestamp(),
            scope: "https://www.googleapis.com/auth/firebase.messaging",
        };
        let private_key = self.service_account.private_key.replace("\\n", "\n");
        let key = EncodingKey::from_rsa_pem(private_key.as_bytes())
            .map_err(|e| DomainError::PushDeliveryFailed(format!("invalid private key: {e}")))?;
        encode(&Header::new(Algorithm::RS256), &claims, &key)
            .map_err(|e| DomainError::PushDeliveryFailed(format!("jwt encode failed: {e}")))
    }

    async fn access_token(&self) -> Result<String, DomainError> {
        {
            let cached = self.cached_token.lock().map_err(|_| {
                DomainError::PushDeliveryFailed("FCM token cache is unavailable".to_string())
            })?;
            if let Some(cached) = cached.as_ref() {
                if cached.expires_at > Instant::now() {
                    return Ok(cached.token.clone());
                }
            }
        }

        let assertion = self.jwt_assertion()?;
        let response = self
            .http
            .post(&self.service_account.token_uri)
            .form(&[
                ("grant_type", "urn:ietf:params:oauth:grant-type:jwt-bearer"),
                ("assertion", &assertion),
            ])
            .send()
            .await
            .map_err(|e| DomainError::PushDeliveryFailed(format!("oauth request failed: {e}")))?;

        if !response.status().is_success() {
            return Err(DomainError::PushDeliveryFailed(format!(
                "oauth token request returned {}",
                response.status()
            )));
        }

        let body: OAuthTokenResponse = response.json().await.map_err(|e| {
            DomainError::PushDeliveryFailed(format!("oauth response parse failed: {e}"))
        })?;

        let ttl = (body.expires_in - 300).max(60);
        *self.cached_token.lock().map_err(|_| {
            DomainError::PushDeliveryFailed("FCM token cache is unavailable".to_string())
        })? = Some(CachedToken {
            token: body.access_token.clone(),
            expires_at: Instant::now() + Duration::from_secs(ttl as u64),
        });

        Ok(body.access_token)
    }

    async fn send_message(
        &self,
        token: &DeviceToken,
        payload: &PushPayload,
    ) -> Result<(), DomainError> {
        let mut call_data = payload.data.clone();
        // Both call use cases publish this stable pair; presentation text is
        // deliberately not used as a protocol discriminator.
        let is_incoming_call =
            call_data.contains_key("channel_id") && call_data.contains_key("caller_id");

        if is_incoming_call {
            call_data.insert("type".to_string(), "INCOMING_CALL".to_string());
            call_data.insert("title".to_string(), payload.title.clone());
            call_data.insert("body".to_string(), payload.body.clone());
            call_data.insert("fullScreenIntent".to_string(), "true".to_string());
            call_data.insert("importance".to_string(), "high".to_string());
            call_data.insert("native_call_ui".to_string(), "true".to_string());
        }

        let access_token = self.access_token().await?;
        let url = format!(
            "{}/v1/projects/{}/messages:send",
            self.fcm_base_url, self.service_account.project_id
        );
        let request = FcmSendRequest {
            message: FcmMessage {
                token: token.token.as_str(),
                notification: (!is_incoming_call).then_some(FcmNotification {
                    title: &payload.title,
                    body: &payload.body,
                }),
                data: if is_incoming_call {
                    &call_data
                } else {
                    &payload.data
                },
                android: is_incoming_call.then_some(FcmAndroid { priority: "high" }),
            },
        };

        let response = self
            .http
            .post(&url)
            .bearer_auth(&access_token)
            .json(&request)
            .send()
            .await
            .map_err(|e| DomainError::PushDeliveryFailed(format!("fcm request failed: {e}")))?;

        if !response.status().is_success() {
            return Err(DomainError::PushDeliveryFailed(format!(
                "fcm returned status {}",
                response.status()
            )));
        }
        Ok(())
    }
}

#[async_trait::async_trait]
impl PushSender for FcmPushSender {
    async fn send(&self, token: &DeviceToken, payload: &PushPayload) -> Result<(), DomainError> {
        self.send_message(token, payload).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    use chrono::TimeZone;
    use kudicall_common::{DeviceTokenId, UserId};
    use kudicall_domain::notification::{DeviceIdentifier, Platform, PushToken};
    use wiremock::matchers::{body_json, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    // Generated fresh at test-run time, never committed: this signs requests
    // to a local `MockServer` only, never a real Google endpoint, but a
    // static key blob has no business sitting in git history regardless —
    // pre-commit's secret scanners correctly flag any committed PEM.
    fn generate_test_rsa_key() -> String {
        let output = std::process::Command::new("openssl")
            .args(["genrsa", "-traditional", "2048"])
            .output()
            .expect("openssl must be on PATH to run this test");
        assert!(output.status.success(), "openssl genrsa failed");
        String::from_utf8(output.stdout).expect("openssl output is valid UTF-8")
    }

    fn sample_service_account(token_uri: String) -> FirebaseServiceAccount {
        FirebaseServiceAccount {
            project_id: "test-project".to_string(),
            client_email: "test@test-project.iam.gserviceaccount.com".to_string(),
            private_key: generate_test_rsa_key(),
            token_uri,
        }
    }

    fn sample_device_token() -> DeviceToken {
        DeviceToken::new(
            DeviceTokenId::generate(),
            UserId::generate(),
            Platform::Android,
            PushToken::parse("device-token").unwrap(),
            DeviceIdentifier::parse("test-device").unwrap(),
            chrono::Utc.timestamp_opt(1_700_000_000, 0).unwrap(),
        )
    }

    fn sample_payload() -> PushPayload {
        PushPayload {
            title: "Hello".to_string(),
            body: "World".to_string(),
            data: BTreeMap::new(),
        }
    }

    fn incoming_call_payload() -> PushPayload {
        PushPayload {
            title: "Incoming call".to_string(),
            body: "You have an incoming call".to_string(),
            data: BTreeMap::from([
                ("call_type".to_string(), "voice".to_string()),
                ("caller_id".to_string(), UserId::generate().to_string()),
                ("channel_id".to_string(), "call-room".to_string()),
                (
                    "livekit_token".to_string(),
                    "wiremock-room-token".to_string(),
                ),
            ]),
        }
    }

    #[tokio::test]
    async fn generic_push_keeps_display_shape_and_reuses_oauth_token() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "test-access-token",
                "expires_in": 3600,
                "token_type": "Bearer"
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/projects/test-project/messages:send"))
            .and(body_json(serde_json::json!({
                "message": {
                    "token": "device-token",
                    "notification": {"title": "Hello", "body": "World"},
                    "data": {}
                }
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "name": "projects/test-project/messages/0"
            })))
            .expect(2)
            .mount(&server)
            .await;

        let sender = FcmPushSender::new(
            reqwest::Client::new(),
            sample_service_account(format!("{}/token", server.uri())),
            server.uri(),
        );
        sender
            .send(&sample_device_token(), &sample_payload())
            .await
            .unwrap();
        sender
            .send(&sample_device_token(), &sample_payload())
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn incoming_call_is_data_only_and_android_high_priority() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "test-access-token",
                "expires_in": 3600
            })))
            .expect(1)
            .mount(&server)
            .await;

        let payload = incoming_call_payload();
        let mut expected_data = payload.data.clone();
        expected_data.insert("type".to_string(), "INCOMING_CALL".to_string());
        expected_data.insert("title".to_string(), payload.title.clone());
        expected_data.insert("body".to_string(), payload.body.clone());
        expected_data.insert("fullScreenIntent".to_string(), "true".to_string());
        expected_data.insert("importance".to_string(), "high".to_string());
        expected_data.insert("native_call_ui".to_string(), "true".to_string());
        Mock::given(method("POST"))
            .and(path("/v1/projects/test-project/messages:send"))
            .and(body_json(serde_json::json!({
                "message": {
                    "token": "device-token",
                    "data": expected_data,
                    "android": {"priority": "high"}
                }
            })))
            .respond_with(ResponseTemplate::new(200))
            .expect(1)
            .mount(&server)
            .await;

        let sender = FcmPushSender::new(
            reqwest::Client::new(),
            sample_service_account(format!("{}/token", server.uri())),
            server.uri(),
        );
        sender.send(&sample_device_token(), &payload).await.unwrap();
    }

    #[tokio::test]
    async fn oauth_token_rejection_maps_to_push_delivery_failed() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(401))
            .expect(1)
            .mount(&server)
            .await;

        let sender = FcmPushSender::new(
            reqwest::Client::new(),
            sample_service_account(format!("{}/token", server.uri())),
            server.uri(),
        );
        let err = sender
            .send(&sample_device_token(), &sample_payload())
            .await
            .unwrap_err();
        assert!(matches!(err, DomainError::PushDeliveryFailed(_)));
    }

    #[tokio::test]
    async fn fcm_rejection_maps_to_push_delivery_failed() {
        let server = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/token"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "access_token": "test-access-token",
                "expires_in": 3600,
                "token_type": "Bearer"
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("POST"))
            .and(path("/v1/projects/test-project/messages:send"))
            .respond_with(ResponseTemplate::new(404).set_body_json(serde_json::json!({
                "error": {"message": "Requested entity was not found."}
            })))
            .expect(1)
            .mount(&server)
            .await;

        let sender = FcmPushSender::new(
            reqwest::Client::new(),
            sample_service_account(format!("{}/token", server.uri())),
            server.uri(),
        );
        let err = sender
            .send(&sample_device_token(), &sample_payload())
            .await
            .unwrap_err();
        assert!(matches!(err, DomainError::PushDeliveryFailed(_)));
    }
}

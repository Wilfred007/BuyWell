//! `CloudflareMediaStorage`: the [`MediaStorage`] adapter. One struct, one
//! implementation, two provider branches inside — `MediaKind::Image` routes
//! to Cloudflare Images, `MediaKind::File` routes to R2. Provider
//! communication failures map to `DomainError::MediaProviderUnavailable`, mirroring
//! `TermiiOtpSender` (`crates/infra/src/termii/mod.rs`); the api layer maps
//! that to a uniform 500 (a client did nothing wrong — the provider is
//! unreachable or misbehaving).

use std::time::Duration;

use aws_sdk_s3::presigning::PresigningConfig;
use kudicall_domain::error::DomainError;
use kudicall_domain::media::{MediaKind, MediaStorage, UploadTicket};
use serde::{Deserialize, Serialize};

/// How long a presigned R2 upload URL stays valid. Not configurable in this
/// first cut — see spec §2 (deferred: TTL tuning).
const R2_UPLOAD_TTL: Duration = Duration::from_secs(900);

/// Cloudflare Images' direct-upload response envelope. `success`/`errors`
/// are Cloudflare's standard API wrapper.
#[derive(Debug, Deserialize)]
struct DirectUploadResponse {
    success: bool,
    result: DirectUploadResult,
    errors: Vec<CloudflareApiError>,
}

#[derive(Debug, Deserialize)]
struct DirectUploadResult {
    id: String,
    #[serde(rename = "uploadURL", default)]
    upload_url: String,
}

#[derive(Debug, Deserialize)]
struct CloudflareApiError {
    #[serde(default)]
    message: String,
}

#[derive(Debug, Serialize)]
struct DummyDirectUploadRequest {}

/// The `CloudflareMediaStorage` adapter.
pub struct CloudflareMediaStorage {
    http: reqwest::Client,
    /// The Cloudflare Images management API base, e.g.
    /// `https://api.cloudflare.com/client/v4/accounts/<account_id>/images`.
    /// Injectable (not hardcoded) so tests can point it at a `wiremock`
    /// server, mirroring `TermiiOtpSender::base_url`.
    images_api_base: String,
    images_api_token: String,
    /// The account's Cloudflare Images delivery base, e.g.
    /// `https://imagedelivery.net/<account_hash>`.
    images_delivery_url: String,
    /// R2 client, already pointed at the account's R2 endpoint with
    /// `region("auto")` — built the same way as legacy's
    /// `create_r2_client` (`cloudflare_service.rs:841-880`).
    s3: aws_sdk_s3::Client,
    r2_bucket: String,
    /// Public base URL objects are served from once uploaded (a configured
    /// R2 custom domain, or the bucket's public dev URL).
    r2_public_url: String,
}

impl CloudflareMediaStorage {
    /// Build the adapter.
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        http: reqwest::Client,
        images_api_base: String,
        images_api_token: String,
        images_delivery_url: String,
        s3: aws_sdk_s3::Client,
        r2_bucket: String,
        r2_public_url: String,
    ) -> Self {
        Self {
            http,
            images_api_base,
            images_api_token,
            images_delivery_url,
            s3,
            r2_bucket,
            r2_public_url,
        }
    }

    async fn issue_file_upload(&self, content_type: &str) -> Result<UploadTicket, DomainError> {
        let key = format!("media/{}", uuid::Uuid::new_v4());
        let presign_config = PresigningConfig::expires_in(R2_UPLOAD_TTL)
            .map_err(|e| DomainError::Storage(format!("r2 presign config invalid: {e}")))?;

        let presigned = self
            .s3
            .put_object()
            .bucket(&self.r2_bucket)
            .key(&key)
            .content_type(content_type)
            .presigned(presign_config)
            .await
            .map_err(|e| {
                DomainError::MediaProviderUnavailable(format!("r2 presign failed: {e}"))
            })?;

        Ok(UploadTicket {
            provider_ref: key,
            upload_url: presigned.uri().to_string(),
        })
    }

    async fn verify_file(&self, provider_ref: &str) -> Result<bool, DomainError> {
        let result = self
            .s3
            .head_object()
            .bucket(&self.r2_bucket)
            .key(provider_ref)
            .send()
            .await;

        match result {
            Ok(_) => Ok(true),
            Err(err) => {
                if err.as_service_error().is_some_and(|e| e.is_not_found()) {
                    Ok(false)
                } else {
                    Err(DomainError::MediaProviderUnavailable(format!(
                        "r2 head_object failed: {err}"
                    )))
                }
            }
        }
    }

    async fn delete_file(&self, provider_ref: &str) -> Result<(), DomainError> {
        self.s3
            .delete_object()
            .bucket(&self.r2_bucket)
            .key(provider_ref)
            .send()
            .await
            .map_err(|e| {
                DomainError::MediaProviderUnavailable(format!("r2 delete_object failed: {e}"))
            })?;
        Ok(())
    }

    async fn issue_image_upload(&self) -> Result<UploadTicket, DomainError> {
        let response = self
            .http
            .post(format!("{}/v2/direct_upload", self.images_api_base))
            .bearer_auth(&self.images_api_token)
            .json(&DummyDirectUploadRequest {})
            .send()
            .await
            .map_err(|e| {
                DomainError::MediaProviderUnavailable(format!(
                    "cloudflare images request failed: {e}"
                ))
            })?;

        if !response.status().is_success() {
            return Err(DomainError::MediaProviderUnavailable(format!(
                "cloudflare images returned status {}",
                response.status()
            )));
        }

        let body: DirectUploadResponse = response.json().await.map_err(|e| {
            DomainError::MediaProviderUnavailable(format!(
                "cloudflare images response parse failed: {e}"
            ))
        })?;

        if !body.success || body.result.upload_url.is_empty() {
            let detail = body
                .errors
                .into_iter()
                .map(|e| e.message)
                .collect::<Vec<_>>()
                .join(", ");
            return Err(DomainError::MediaProviderUnavailable(format!(
                "cloudflare images direct_upload failed: {detail}"
            )));
        }

        Ok(UploadTicket {
            provider_ref: body.result.id,
            upload_url: body.result.upload_url,
        })
    }

    async fn verify_image(&self, provider_ref: &str) -> Result<bool, DomainError> {
        let response = self
            .http
            .get(format!("{}/v1/{}", self.images_api_base, provider_ref))
            .bearer_auth(&self.images_api_token)
            .send()
            .await
            .map_err(|e| {
                DomainError::MediaProviderUnavailable(format!(
                    "cloudflare images request failed: {e}"
                ))
            })?;

        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(false);
        }
        if !response.status().is_success() {
            return Err(DomainError::MediaProviderUnavailable(format!(
                "cloudflare images returned status {}",
                response.status()
            )));
        }
        Ok(true)
    }

    async fn delete_image(&self, provider_ref: &str) -> Result<(), DomainError> {
        let response = self
            .http
            .delete(format!("{}/v1/{}", self.images_api_base, provider_ref))
            .bearer_auth(&self.images_api_token)
            .send()
            .await
            .map_err(|e| {
                DomainError::MediaProviderUnavailable(format!(
                    "cloudflare images request failed: {e}"
                ))
            })?;

        if !response.status().is_success() && response.status() != reqwest::StatusCode::NOT_FOUND {
            return Err(DomainError::MediaProviderUnavailable(format!(
                "cloudflare images returned status {}",
                response.status()
            )));
        }
        Ok(())
    }
}

#[async_trait::async_trait]
impl MediaStorage for CloudflareMediaStorage {
    async fn issue_upload(
        &self,
        kind: MediaKind,
        content_type: &str,
    ) -> Result<UploadTicket, DomainError> {
        match kind {
            MediaKind::Image => self.issue_image_upload().await,
            MediaKind::File => self.issue_file_upload(content_type).await,
        }
    }

    async fn verify(&self, kind: MediaKind, provider_ref: &str) -> Result<bool, DomainError> {
        match kind {
            MediaKind::Image => self.verify_image(provider_ref).await,
            MediaKind::File => self.verify_file(provider_ref).await,
        }
    }

    fn public_url(&self, kind: MediaKind, provider_ref: &str) -> String {
        match kind {
            MediaKind::Image => format!("{}/{}/public", self.images_delivery_url, provider_ref),
            MediaKind::File => format!(
                "{}/{}",
                self.r2_public_url.trim_end_matches('/'),
                provider_ref
            ),
        }
    }

    async fn delete(&self, kind: MediaKind, provider_ref: &str) -> Result<(), DomainError> {
        match kind {
            MediaKind::Image => self.delete_image(provider_ref).await,
            MediaKind::File => self.delete_file(provider_ref).await,
        }
    }
}

// `verify_file`/`delete_file`'s provider-response branches (the
// `is_not_found()` check in particular) are implemented against the real,
// confirmed `aws-sdk-s3` 1.103 API (`HeadObjectError::is_not_found()`,
// verified by reading the vendored crate source, not guessed) but are **not**
// covered by an automated test in this slice. There is no R2 sandbox in this
// environment to test against (hitting a real provider
// sandbox in tests is forbidden), and standing up `aws-smithy-http-client`'s
// `StaticReplayClient` test harness pulls in four more transitive dev-only
// crates (`aws-smithy-http-client`, `aws-smithy-runtime-api`,
// `aws-smithy-types`, `http`) for a first-cut slice — disproportionate scope
// for one branch. `issue_file_upload` (pure local presigning, no network) and
// `public_url`'s File arm are tested below.
#[cfg(test)]
mod tests {
    use serde_json::json;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;

    fn dummy_s3_client() -> aws_sdk_s3::Client {
        let config = aws_sdk_s3::config::Config::builder()
            .behavior_version(aws_sdk_s3::config::BehaviorVersion::latest())
            .region(aws_sdk_s3::config::Region::new("auto"))
            .credentials_provider(aws_sdk_s3::config::Credentials::new(
                "test-access-key",
                "test-secret-key",
                None,
                None,
                "test",
            ))
            .endpoint_url("https://r2.example.test")
            .build();
        aws_sdk_s3::Client::from_conf(config)
    }

    fn storage(mock_uri: &str) -> CloudflareMediaStorage {
        CloudflareMediaStorage::new(
            reqwest::Client::new(),
            mock_uri.to_string(),
            "test-token".to_string(),
            format!("{mock_uri}/deliver"),
            dummy_s3_client(),
            "test-bucket".to_string(),
            "https://r2-public.example.test".to_string(),
        )
    }

    #[test]
    fn public_url_is_pure_string_formatting() {
        let storage = storage("https://mock.test");
        assert_eq!(
            storage.public_url(MediaKind::Image, "img-123"),
            "https://mock.test/deliver/img-123/public"
        );
        assert_eq!(
            storage.public_url(MediaKind::File, "media/some-uuid"),
            "https://r2-public.example.test/media/some-uuid"
        );
    }

    #[tokio::test]
    async fn issue_file_upload_generates_a_media_prefixed_key_and_a_presigned_url() {
        let storage = storage("https://mock.test");
        let ticket = storage
            .issue_upload(MediaKind::File, "application/pdf")
            .await
            .unwrap();

        assert!(ticket.provider_ref.starts_with("media/"));
        assert!(uuid::Uuid::parse_str(ticket.provider_ref.trim_start_matches("media/")).is_ok());
        assert!(ticket.upload_url.contains("r2.example.test"));
        assert!(ticket.upload_url.contains(&ticket.provider_ref));
        // A presigned PUT carries SigV4 query params, not just the bare key.
        assert!(ticket.upload_url.contains("X-Amz-Signature"));
    }

    #[tokio::test]
    async fn issue_upload_parses_provider_ref_and_upload_url() {
        let mock = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v2/direct_upload"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "success": true,
                "result": { "id": "img-abc", "uploadURL": "https://upload.example/abc" },
                "errors": [],
                "messages": [],
            })))
            .mount(&mock)
            .await;

        let storage = storage(&mock.uri());
        let ticket = storage
            .issue_upload(MediaKind::Image, "image/png")
            .await
            .unwrap();

        assert_eq!(ticket.provider_ref, "img-abc");
        assert_eq!(ticket.upload_url, "https://upload.example/abc");
    }

    #[tokio::test]
    async fn issue_upload_maps_a_provider_error_to_storage() {
        let mock = MockServer::start().await;
        Mock::given(method("POST"))
            .and(path("/v2/direct_upload"))
            .respond_with(ResponseTemplate::new(500))
            .mount(&mock)
            .await;

        let storage = storage(&mock.uri());
        let err = storage
            .issue_upload(MediaKind::Image, "image/png")
            .await
            .unwrap_err();
        assert!(matches!(err, DomainError::MediaProviderUnavailable(_)));
    }

    #[tokio::test]
    async fn verify_returns_true_on_200() {
        let mock = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/img-abc"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&mock)
            .await;

        let storage = storage(&mock.uri());
        assert!(storage.verify(MediaKind::Image, "img-abc").await.unwrap());
    }

    #[tokio::test]
    async fn verify_returns_false_on_404() {
        let mock = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path("/v1/img-missing"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&mock)
            .await;

        let storage = storage(&mock.uri());
        assert!(!storage
            .verify(MediaKind::Image, "img-missing")
            .await
            .unwrap());
    }

    #[tokio::test]
    async fn delete_succeeds_on_200() {
        let mock = MockServer::start().await;
        Mock::given(method("DELETE"))
            .and(path("/v1/img-abc"))
            .respond_with(ResponseTemplate::new(200))
            .mount(&mock)
            .await;

        let storage = storage(&mock.uri());
        storage.delete(MediaKind::Image, "img-abc").await.unwrap();
    }

    #[tokio::test]
    async fn delete_treats_a_404_as_already_deleted() {
        let mock = MockServer::start().await;
        Mock::given(method("DELETE"))
            .and(path("/v1/img-gone"))
            .respond_with(ResponseTemplate::new(404))
            .mount(&mock)
            .await;

        let storage = storage(&mock.uri());
        storage.delete(MediaKind::Image, "img-gone").await.unwrap();
    }
}

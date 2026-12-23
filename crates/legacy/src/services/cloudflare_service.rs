use crate::{config::Config, errors::AppError};
use aws_config::Region;
use aws_sdk_s3::config::Credentials;
use aws_sdk_s3::primitives::ByteStream;
use aws_sdk_s3::Client as S3Client;
use bytes::Bytes;
use log::{debug, error, info, warn};
use rand;
use reqwest::{multipart, Body, Client};
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::RwLock;
use tokio::time::sleep;

#[derive(Debug, Serialize, Deserialize)]
pub struct CloudflareDirectUploadResponse {
    pub success: bool,
    pub result: CloudflareUploadResult,
    pub errors: Vec<String>,
    pub messages: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CloudflareUploadResult {
    pub id: String,
    #[serde(rename = "uploadURL", default)]
    pub upload_url: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CloudflareImageResponse {
    pub success: bool,
    pub result: CloudflareImageResult,
    pub errors: Vec<String>,
    pub messages: Vec<String>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CloudflareImageResult {
    pub id: String,
    pub filename: String,
    pub uploaded: String,
    pub variants: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub meta: Option<serde_json::Value>,
    #[serde(rename = "requireSignedURLs", skip_serializing_if = "Option::is_none")]
    pub require_signed_urls: Option<bool>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CloudflareUploadConfig {
    pub max_size_bytes: usize,
    pub allowed_types: Vec<String>,
    pub expiry_hours: u32,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CloudflareUploadUrlResponse {
    pub upload_url: String,
    pub image_id: String,
    pub expiry: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upload_config: Option<CloudflareUploadConfig>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CloudflareUploadFromUrlRequest {
    pub url: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub require_signed_url: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<serde_json::Value>,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct CloudflareUpdateImageRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub require_signed_url: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub metadata: Option<serde_json::Value>,
}

/// Represents the type of entity that owns an image
#[derive(Debug, Clone, Copy)]
pub enum ImageOwnerType {
    User,
    Store,
    Product,
}

/// Represents a specific type of image for an entity
#[derive(Debug, Clone, Copy)]
pub enum ImageType {
    Profile,
    Logo,
    Banner,
    Product,
}
#[derive(Debug, Clone)]
struct BatchTokenCache {
    token: String,
    expires_at: Instant,
}

#[derive(Debug, Clone)]
pub struct CloudflareService {
    config: Config,
    http_client: Client,
    batch_token_cache: Arc<RwLock<Option<BatchTokenCache>>>,
    /// Base URL for the Cloudflare Images API (`https://api.cloudflare.com` in
    /// production). Overridable so tests can point `upload_image` at a wiremock
    /// server instead of the real Cloudflare endpoint.
    base_url: String,
}
#[derive(Debug, Serialize, Deserialize)]
pub struct ImageOperation {
    pub operation: String,
    pub image_id: String,
    pub display_order: Option<i32>,
}

impl CloudflareService {
    pub fn new(config: Config) -> Self {
        Self::build(
            config,
            "https://api.cloudflare.com".to_string(),
            Duration::from_secs(10),
        )
    }

    /// Test-only constructor: lets a test point `upload_image` at a mock
    /// server and pick a short per-attempt timeout instead of waiting on the
    /// real 10s production value.
    #[cfg(test)]
    pub fn with_base_url_and_timeout(config: Config, base_url: String, timeout: Duration) -> Self {
        Self::build(config, base_url, timeout)
    }

    fn build(config: Config, base_url: String, timeout: Duration) -> Self {
        // Server-to-Cloudflare calls stay on a fast datacenter path, so 10s per
        // attempt is generous. Combined with upload_image_with_retry's backoff,
        // this keeps the worst-case total under the mobile client's 60s request
        // timeout — a 30s value here let retries stack past that budget and the
        // client would abort the socket before the (still in-flight) upload
        // could ever answer it.
        let client = Client::builder()
            .timeout(timeout)
            .build()
            .unwrap_or_else(|_| Client::new());

        Self {
            config,
            http_client: client,
            batch_token_cache: Arc::new(RwLock::new(None)),
            base_url,
        }
    }

    /// Get the CDN URL for an image
    pub fn get_image_url(&self, image_id: &str) -> String {
        format!(
            "{}/{}/public",
            self.config.cloudflare.delivery_url, image_id
        )
    }

    /// Generate a direct upload URL for Cloudflare Images
    pub async fn generate_upload_url(&self) -> Result<CloudflareUploadResult, AppError> {
        let url = format!(
            "https://api.cloudflare.com/client/v4/accounts/{}/images/v2/direct_upload",
            self.config.cloudflare.account_id
        );

        info!("Generating Cloudflare direct upload URL");

        let response = self
            .http_client
            .post(&url)
            .header(
                "Authorization",
                format!("Bearer {}", self.config.cloudflare.api_token),
            )
            .header("Content-Type", "application/json")
            .send()
            .await
            .map_err(|e| {
                error!("Cloudflare direct upload URL request failed: {}", e);
                AppError::ExternalServiceError(format!(
                    "Failed to communicate with Cloudflare Images API: {}",
                    e
                ))
            })?;

        if !response.status().is_success() {
            let error_text = response.text().await.unwrap_or_default();
            error!("Cloudflare API error: {}", error_text);
            return Err(AppError::ExternalServiceError(format!(
                "Cloudflare Images API error: {}",
                error_text
            )));
        }

        let response_body = response.text().await?;
        // Raw provider response (carries the signed upload URL): debug only.
        debug!("Cloudflare API raw response: {}", response_body);
        let upload_response: CloudflareDirectUploadResponse = serde_json::from_str(&response_body)
            .map_err(|e| {
                AppError::SerializationError(format!(
                    "Failed to parse Cloudflare direct upload response: {}",
                    e
                ))
            })?;

        if !upload_response.success {
            let errors = upload_response.errors.join(", ");
            return Err(AppError::ExternalServiceError(format!(
                "Cloudflare direct upload failed: {}",
                errors
            )));
        }

        // Check if upload_url is empty and handle accordingly
        if upload_response.result.upload_url.is_empty() {
            return Err(AppError::ExternalServiceError(
                "Cloudflare direct upload response missing upload_url".to_string(),
            ));
        }

        Ok(upload_response.result)
    }

    /// Generate a complete upload URL response with configuration
    pub async fn generate_upload_url_with_config(
        &self,
        include_config: bool,
    ) -> Result<CloudflareUploadUrlResponse, AppError> {
        let upload_result = self.generate_upload_url().await?;

        // Calculate expiry time (6 hours from now by default)
        let expiry_hours = self.config.cloudflare.upload_expiry_hours.unwrap_or(6);
        let expiry = chrono::Utc::now() + chrono::Duration::hours(expiry_hours as i64);

        let mut response = CloudflareUploadUrlResponse {
            upload_url: upload_result.upload_url,
            image_id: upload_result.id,
            expiry: expiry.to_rfc3339(),
            upload_config: None,
        };

        if include_config {
            response.upload_config = Some(CloudflareUploadConfig {
                max_size_bytes: self
                    .config
                    .cloudflare
                    .max_file_size_bytes
                    .unwrap_or(10485760), // 10MB default
                allowed_types: self
                    .config
                    .cloudflare
                    .allowed_mime_types
                    .clone()
                    .unwrap_or_else(|| {
                        vec![
                            "image/jpeg".to_string(),
                            "image/png".to_string(),
                            "image/gif".to_string(),
                            "image/webp".to_string(),
                            "image/svg+xml".to_string(),
                        ]
                    }),
                expiry_hours,
            });
        }

        Ok(response)
    }

    /// Upload an image directly from a URL
    pub async fn upload_image_from_url(
        &self,
        image_url: &str,
        owner_type: ImageOwnerType,
        image_type: ImageType,
        metadata: Option<serde_json::Value>,
    ) -> Result<CloudflareImageResult, AppError> {
        let url = format!(
            "https://api.cloudflare.com/client/v4/accounts/{}/images/v1",
            self.config.cloudflare.account_id
        );

        info!("Uploading image from URL to Cloudflare: {}", image_url);

        // Create metadata with owner and image type information
        let combined_metadata = if let Some(mut meta) = metadata {
            if let serde_json::Value::Object(ref mut map) = meta {
                map.insert(
                    "owner_type".to_string(),
                    serde_json::Value::String(format!("{:?}", owner_type)),
                );
                map.insert(
                    "image_type".to_string(),
                    serde_json::Value::String(format!("{:?}", image_type)),
                );
            }
            meta
        } else {
            let mut meta = serde_json::Map::new();
            meta.insert(
                "owner_type".to_string(),
                serde_json::Value::String(format!("{:?}", owner_type)),
            );
            meta.insert(
                "image_type".to_string(),
                serde_json::Value::String(format!("{:?}", image_type)),
            );
            serde_json::Value::Object(meta)
        };

        let payload = CloudflareUploadFromUrlRequest {
            url: image_url.to_string(),
            require_signed_url: None,
            metadata: Some(combined_metadata),
        };

        let response = self
            .http_client
            .post(&url)
            .header(
                "Authorization",
                format!("Bearer {}", self.config.cloudflare.api_token),
            )
            .header("Content-Type", "application/json")
            .json(&payload)
            .send()
            .await
            .map_err(|e| {
                error!("Cloudflare image upload from URL request failed: {}", e);
                AppError::ExternalServiceError(format!(
                    "Failed to communicate with Cloudflare Images API: {}",
                    e
                ))
            })?;

        if !response.status().is_success() {
            let error_text = response.text().await.unwrap_or_default();
            error!("Cloudflare API error: {}", error_text);
            return Err(AppError::ExternalServiceError(format!(
                "Cloudflare Images API error: {}",
                error_text
            )));
        }

        let image_response: CloudflareImageResponse = response.json().await.map_err(|e| {
            AppError::SerializationError(format!(
                "Failed to parse Cloudflare image upload response: {}",
                e
            ))
        })?;

        if !image_response.success {
            let errors = image_response.errors.join(", ");
            return Err(AppError::ExternalServiceError(format!(
                "Cloudflare image upload failed: {}",
                errors
            )));
        }

        Ok(image_response.result)
    }

    /// Upload an image directly from bytes
    pub async fn upload_image(
        &self,
        file_name: &str,
        image_data: Bytes,
        content_type: &str,
        owner_type: ImageOwnerType,
        image_type: ImageType,
        metadata: Option<serde_json::Value>,
    ) -> Result<CloudflareImageResult, AppError> {
        let url = format!(
            "{}/client/v4/accounts/{}/images/v1",
            self.base_url, self.config.cloudflare.account_id
        );

        info!("Uploading image to Cloudflare: {}", file_name);

        // Create metadata with owner and image type information
        let combined_metadata = if let Some(mut meta) = metadata {
            if let serde_json::Value::Object(ref mut map) = meta {
                map.insert(
                    "owner_type".to_string(),
                    serde_json::Value::String(format!("{:?}", owner_type)),
                );
                map.insert(
                    "image_type".to_string(),
                    serde_json::Value::String(format!("{:?}", image_type)),
                );
            }
            serde_json::to_string(&meta).unwrap_or_default()
        } else {
            let mut meta = serde_json::Map::new();
            meta.insert(
                "owner_type".to_string(),
                serde_json::Value::String(format!("{:?}", owner_type)),
            );
            meta.insert(
                "image_type".to_string(),
                serde_json::Value::String(format!("{:?}", image_type)),
            );
            serde_json::to_string(&serde_json::Value::Object(meta)).unwrap_or_default()
        };

        // Create multipart form
        let form = multipart::Form::new()
            .text("requireSignedURLs", "false")
            .text("metadata", combined_metadata)
            .part(
                "file",
                multipart::Part::stream(Body::from(image_data))
                    .file_name(file_name.to_string())
                    .mime_str(content_type)
                    .map_err(|e| {
                        error!("Failed to create multipart form part: {}", e);
                        AppError::ValidationError(format!("Invalid content type: {}", content_type))
                    })?,
            );

        let response = self
            .http_client
            .post(&url)
            .header(
                "Authorization",
                format!("Bearer {}", self.config.cloudflare.api_token),
            )
            .multipart(form)
            .send()
            .await
            .map_err(|e| {
                error!("Cloudflare image upload request failed: {}", e);
                // reqwest::Error's Display never surfaces "timed out" or the
                // connect-failure text (that lives on the hidden source(), not
                // the top-level message) — upload_image_with_retry's
                // should_retry only has this string to work with, so classify
                // here, at the point where is_timeout()/is_connect() are still
                // available, instead of leaving retry to guess from prose.
                let reason = if e.is_timeout() {
                    "timed out"
                } else if e.is_connect() {
                    "connection failed"
                } else {
                    "request failed"
                };
                AppError::ExternalServiceError(format!(
                    "Failed to communicate with Cloudflare Images API ({reason}): {e}"
                ))
            })?;

        if !response.status().is_success() {
            let error_text = response.text().await.unwrap_or_default();
            error!("Cloudflare API error: {}", error_text);
            return Err(AppError::ExternalServiceError(format!(
                "Cloudflare Images API error: {}",
                error_text
            )));
        }

        let image_response: CloudflareImageResponse = response.json().await.map_err(|e| {
            AppError::SerializationError(format!(
                "Failed to parse Cloudflare image upload response: {}",
                e
            ))
        })?;

        if !image_response.success {
            let errors = image_response.errors.join(", ");
            return Err(AppError::ExternalServiceError(format!(
                "Cloudflare image upload failed: {}",
                errors
            )));
        }

        Ok(image_response.result)
    }

    /// Update image metadata
    pub async fn update_image(
        &self,
        image_id: &str,
        metadata: Option<serde_json::Value>,
    ) -> Result<CloudflareImageResult, AppError> {
        let url = format!(
            "https://api.cloudflare.com/client/v4/accounts/{}/images/v1/{}",
            self.config.cloudflare.account_id, image_id
        );

        info!("Updating image metadata for Cloudflare image: {}", image_id);

        let payload = CloudflareUpdateImageRequest {
            require_signed_url: None,
            metadata,
        };

        let response = self
            .http_client
            .patch(&url)
            .header(
                "Authorization",
                format!("Bearer {}", self.config.cloudflare.api_token),
            )
            .header("Content-Type", "application/json")
            .json(&payload)
            .send()
            .await
            .map_err(|e| {
                error!("Cloudflare image update request failed: {}", e);
                AppError::ExternalServiceError(format!(
                    "Failed to communicate with Cloudflare Images API: {}",
                    e
                ))
            })?;

        if !response.status().is_success() {
            let error_text = response.text().await.unwrap_or_default();
            error!("Cloudflare API error: {}", error_text);
            return Err(AppError::ExternalServiceError(format!(
                "Cloudflare Images API error: {}",
                error_text
            )));
        }

        let image_response: CloudflareImageResponse = response.json().await.map_err(|e| {
            AppError::SerializationError(format!(
                "Failed to parse Cloudflare image update response: {}",
                e
            ))
        })?;

        if !image_response.success {
            let errors = image_response.errors.join(", ");
            return Err(AppError::ExternalServiceError(format!(
                "Cloudflare image update failed: {}",
                errors
            )));
        }

        Ok(image_response.result)
    }

    /// Delete an image from Cloudflare Images
    pub async fn delete_image(&self, image_id: &str) -> Result<(), AppError> {
        let url = format!(
            "https://api.cloudflare.com/client/v4/accounts/{}/images/v1/{}",
            self.config.cloudflare.account_id, image_id
        );

        info!("Deleting image from Cloudflare: {}", image_id);

        let response = self
            .http_client
            .delete(&url)
            .header(
                "Authorization",
                format!("Bearer {}", self.config.cloudflare.api_token),
            )
            .send()
            .await
            .map_err(|e| {
                error!("Cloudflare image deletion request failed: {}", e);
                AppError::ExternalServiceError(format!(
                    "Failed to communicate with Cloudflare Images API: {}",
                    e
                ))
            })?;

        if !response.status().is_success() {
            let error_text = response.text().await.unwrap_or_default();
            error!("Cloudflare API error: {}", error_text);
            return Err(AppError::ExternalServiceError(format!(
                "Cloudflare Images API error: {}",
                error_text
            )));
        }

        Ok(())
    }

    /// Get image details from Cloudflare Images
    pub async fn get_image_details(
        &self,
        image_id: &str,
    ) -> Result<CloudflareImageResult, AppError> {
        let url = format!(
            "https://api.cloudflare.com/client/v4/accounts/{}/images/v1/{}",
            self.config.cloudflare.account_id, image_id
        );

        info!("Getting image details from Cloudflare: {}", image_id);

        let response = self
            .http_client
            .get(&url)
            .header(
                "Authorization",
                format!("Bearer {}", self.config.cloudflare.api_token),
            )
            .send()
            .await
            .map_err(|e| {
                error!("Cloudflare image details request failed: {}", e);
                AppError::ExternalServiceError(format!(
                    "Failed to communicate with Cloudflare Images API: {}",
                    e
                ))
            })?;

        if !response.status().is_success() {
            let error_text = response.text().await.unwrap_or_default();
            error!("Cloudflare API error: {}", error_text);
            return Err(AppError::ExternalServiceError(format!(
                "Cloudflare Images API error: {}",
                error_text
            )));
        }

        let image_response: CloudflareImageResponse = response.json().await.map_err(|e| {
            AppError::SerializationError(format!(
                "Failed to parse Cloudflare image details response: {}",
                e
            ))
        })?;

        if !image_response.success {
            let errors = image_response.errors.join(", ");
            return Err(AppError::ExternalServiceError(format!(
                "Cloudflare image details failed: {}",
                errors
            )));
        }

        Ok(image_response.result)
    }

    /// Upload image with retry logic
    pub async fn upload_image_with_retry(
        &self,
        file_name: &str,
        image_data: Bytes,
        content_type: &str,
        owner_type: ImageOwnerType,
        image_type: ImageType,
        metadata: Option<serde_json::Value>,
        max_retries: u32,
    ) -> Result<CloudflareImageResult, AppError> {
        let mut retries = 0;
        let _start_time = Instant::now();

        loop {
            match self
                .upload_image(
                    file_name,
                    image_data.clone(),
                    content_type,
                    owner_type,
                    image_type,
                    metadata.clone(),
                )
                .await
            {
                Ok(result) => {
                    if retries > 0 {
                        info!("Successfully uploaded image after {} retries", retries);
                    }
                    return Ok(result);
                }
                Err(e) => {
                    // Don't retry if we've reached the maximum
                    if retries >= max_retries {
                        error!(
                            "Failed to upload image after {} retries: {}",
                            max_retries, e
                        );
                        return Err(e);
                    }

                    // Determine if error is retryable (network or server errors)
                    let should_retry = match &e {
                        AppError::ExternalServiceError(msg) => {
                            msg.contains("429")
                                || msg.contains("500")
                                || msg.contains("503")
                                || msg.contains("timed out")
                                || msg.contains("connection")
                        }
                        _ => false,
                    };

                    if !should_retry {
                        error!("Non-retryable error occurred during image upload: {}", e);
                        return Err(e);
                    }

                    // Calculate backoff time with jitter
                    let base_backoff = 2u64.pow(retries);
                    let max_jitter = if base_backoff > 10 { 10 } else { base_backoff };
                    let jitter = rand::random::<u64>() % (max_jitter + 1);
                    let backoff_ms = (base_backoff * 1000) + (jitter * 100);

                    warn!(
                        "Retrying image upload in {}ms (retry {}/{}): {}",
                        backoff_ms,
                        retries + 1,
                        max_retries,
                        e
                    );

                    // Sleep with backoff before retrying
                    sleep(Duration::from_millis(backoff_ms)).await;

                    retries += 1;
                }
            }
        }
    }

    pub async fn get_batch_token(&self) -> Result<String, AppError> {
        // Check cache first
        {
            let cache = self.batch_token_cache.read().await;
            if let Some(cached) = cache.as_ref() {
                if cached.expires_at > Instant::now() {
                    info!("Using cached batch token");
                    return Ok(cached.token.clone());
                }
            }
        }

        info!("Fetching new batch token from Cloudflare");
        let url = format!(
            "https://api.cloudflare.com/client/v4/accounts/{}/images/v1/batch_token",
            self.config.cloudflare.account_id
        );
        let response = self
            .http_client
            .get(&url)
            .header(
                "Authorization",
                format!("Bearer {}", self.config.cloudflare.api_token),
            )
            .send()
            .await
            .map_err(|e| {
                AppError::ExternalServiceError(format!("Failed to get batch token: {}", e))
            })?;

        let response_body: serde_json::Value = response.json().await.map_err(|e| {
            AppError::SerializationError(format!("Failed to parse batch token response: {}", e))
        })?;
        let token =
            response_body["result"]["token"]
                .as_str()
                .ok_or(AppError::ExternalServiceError(
                    "Missing token in response".to_string(),
                ))?;

        // Cache the token for 30 minutes
        {
            let mut cache = self.batch_token_cache.write().await;
            *cache = Some(BatchTokenCache {
                token: token.to_string(),
                expires_at: Instant::now() + Duration::from_secs(30 * 60), // 30 minutes
            });
        }

        info!("Cached new batch token");
        Ok(token.to_string())
    }

    /// Upload an image using the batch API
    pub async fn upload_image_to_batch(
        &self,
        batch_token: &str,
        file_name: &str,
        image_data: Bytes,
        content_type: &str,
        metadata: Option<serde_json::Value>,
    ) -> Result<CloudflareImageResult, AppError> {
        let url = "https://batch.imagedelivery.net/images/v1";
        let mut retries = 0;
        let max_retries = 3;

        loop {
            // Create a new Form for each attempt
            let form = multipart::Form::new()
                .text("requireSignedURLs", "false")
                .text(
                    "metadata",
                    serde_json::to_string(&metadata).unwrap_or_default(),
                )
                .part(
                    "file",
                    multipart::Part::stream(Body::from(image_data.clone())) // Clone Bytes, which is cheap
                        .file_name(file_name.to_string())
                        .mime_str(content_type)
                        .map_err(|e| {
                            AppError::ValidationError(format!(
                                "Invalid content type: {}",
                                content_type
                            ))
                        })?,
                );

            let response = self
                .http_client
                .post(url)
                .header("Authorization", format!("Bearer {}", batch_token))
                .multipart(form)
                .send()
                .await
                .map_err(|e| {
                    error!("Failed to upload image to batch: {}", e);
                    AppError::ExternalServiceError(format!(
                        "Failed to upload image to batch: {}",
                        e
                    ))
                });

            match response {
                Ok(res) => {
                    let status = res.status();
                    let body = res.text().await.unwrap_or_default();
                    if status.is_success() {
                        let image_response: CloudflareImageResponse = serde_json::from_str(&body)
                            .map_err(|e| {
                            AppError::SerializationError(format!(
                                "Failed to parse batch upload response: {}",
                                e
                            ))
                        })?;
                        if !image_response.success {
                            let errors = image_response.errors.join(", ");
                            return Err(AppError::ExternalServiceError(format!(
                                "Batch image upload failed: {}",
                                errors
                            )));
                        }
                        return Ok(image_response.result);
                    } else if retries >= max_retries {
                        error!(
                            "Failed to upload image after {} retries: Status {}, Body: {}",
                            max_retries, status, body
                        );
                        return Err(AppError::ExternalServiceError(format!(
                            "Failed to upload image after {} retries: Status {}",
                            max_retries, status
                        )));
                    }
                }
                Err(e) => {
                    if retries >= max_retries {
                        return Err(e);
                    }
                }
            }

            retries += 1;
            let backoff = Duration::from_millis(1000 * 2u64.pow(retries as u32));
            warn!(
                "Retrying upload in {}ms (retry {}/{})",
                backoff.as_millis(),
                retries,
                max_retries
            );
            sleep(backoff).await;
        }
    }

    /// Create S3-compatible R2 client
    pub async fn create_r2_client(&self) -> Result<S3Client, AppError> {
        let endpoint =
            self.config.cloudflare.r2_endpoint.as_ref().ok_or_else(|| {
                AppError::ValidationError("R2 endpoint not configured".to_string())
            })?;

        let access_key = self
            .config
            .cloudflare
            .r2_access_key_id
            .as_ref()
            .ok_or_else(|| {
                AppError::ValidationError("R2 access key ID not configured".to_string())
            })?;

        let secret_key = self
            .config
            .cloudflare
            .r2_secret_access_key
            .as_ref()
            .ok_or_else(|| {
                AppError::ValidationError("R2 secret access key not configured".to_string())
            })?;

        let credentials = Credentials::new(access_key, secret_key, None, None, "cloudflare-r2");

        // Use "auto" region directly for Cloudflare R2 - don't try AWS IMDS
        let region = Region::new("auto");

        // Build S3 config directly without loading from environment/IMDS
        // This avoids the IMDS timeout issue when using Cloudflare R2
        let s3_config = aws_sdk_s3::config::Config::builder()
            .behavior_version(aws_sdk_s3::config::BehaviorVersion::latest())
            .region(region)
            .credentials_provider(credentials)
            .endpoint_url(endpoint)
            .build();

        Ok(S3Client::from_conf(s3_config))
    }

    /// Upload file to R2 storage
    pub async fn upload_to_r2(
        &self,
        file_name: &str,
        file_data: Bytes,
        content_type: &str,
    ) -> Result<String, AppError> {
        let bucket_name = self
            .config
            .cloudflare
            .r2_bucket_name
            .as_ref()
            .ok_or_else(|| {
                AppError::ValidationError("R2 bucket name not configured".to_string())
            })?;

        info!(
            "Uploading file to R2: {} ({} bytes)",
            file_name,
            file_data.len()
        );

        let client = self.create_r2_client().await?;

        // Generate unique key for the file (chat/{uuid}/{filename})
        let file_uuid = uuid::Uuid::new_v4();
        let key = format!("chat/{}/{}", file_uuid, file_name);

        let body = ByteStream::from(file_data);

        client
            .put_object()
            .bucket(bucket_name)
            .key(&key)
            .content_type(content_type)
            .body(body)
            .send()
            .await
            .map_err(|e| {
                error!("R2 upload failed: {}", e);
                AppError::ExternalServiceError(format!("R2 upload failed: {}", e))
            })?;

        info!("Successfully uploaded file to R2: {}", key);

        // Return public URL
        if let Some(public_url) = &self.config.cloudflare.r2_public_url {
            Ok(format!("{}/{}", public_url.trim_end_matches('/'), key))
        } else {
            // Fallback: Construct URL from endpoint and bucket
            let endpoint = self.config.cloudflare.r2_endpoint.as_ref().unwrap();
            // Remove trailing slash if present
            let endpoint = endpoint.trim_end_matches('/');
            Ok(format!("{}/{}/{}", endpoint, bucket_name, key))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::*;
    use wiremock::matchers::method;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn test_config() -> Config {
        Config {
            server: ServerConfig {
                host: "0.0.0.0".to_string(),
                port: 8080,
            },
            database: DatabaseConfig {
                url: "postgres://test".to_string(),
                max_connections: 1,
            },
            redis: RedisConfig {
                url: "redis://test".to_string(),
            },
            auth: AuthConfig {
                session_duration_hours: 1,
                jwt_secret: "test_secret".to_string(),
                otp_expiry_minutes: 5,
            },
            termii: TermiiConfig {
                api_key: "test".to_string(),
                base_url: "https://example.test".to_string(),
                message_type: "ALPHANUMERIC".to_string(),
                from: "N-Alert".to_string(),
                channel: "dnd".to_string(),
                pin_attempts: 10,
                pin_length: 6,
                pin_placeholder: "< 1234 >".to_string(),
                pin_type: "NUMERIC".to_string(),
                email_configuration_id: "test".to_string(),
            },
            kyc: KycConfig {
                paystack_base_url: "https://example.test".to_string(),
                paystack_secret_key: "test".to_string(),
            },
            cloudflare: CloudflareConfig {
                account_id: "acct-test".to_string(),
                api_token: "test-token".to_string(),
                delivery_url: "https://imagedelivery.test/x".to_string(),
                email: "ops@example.test".to_string(),
                upload_expiry_hours: None,
                max_file_size_bytes: None,
                allowed_mime_types: None,
                r2_bucket_name: None,
                r2_access_key_id: None,
                r2_secret_access_key: None,
                r2_endpoint: None,
                r2_public_url: None,
            },
            google: GoogleConfig {
                vision_api_key: None,
                gemini_api_key: None,
                service_account_type: None,
                project_id: None,
                private_key_id: None,
                private_key: None,
                client_email: None,
                client_id: None,
                auth_uri: None,
                token_uri: None,
                auth_provider_x509_cert_url: None,
                client_x509_cert_url: None,
                universe_domain: None,
            },
            typesense: TypesenseConfig {
                host: "localhost".to_string(),
                api_key: "test".to_string(),
                model_name: "test".to_string(),
            },
            clip: ClipConfig {
                model_name: "test".to_string(),
                model_revision: "main".to_string(),
                embedding_dimension: 512,
                batch_size: 1,
                device: "cpu".to_string(),
                install_enabled: false,
            },
            frontend: FrontendConfig {
                frontend_url: "https://example.test".to_string(),
            },
            qdrant: QdrantConfig {
                url: "http://localhost:6333".to_string(),
                api_key: None,
                collection_name: "test".to_string(),
            },
            firebase: FirebaseConfig {
                project_id: "test".to_string(),
                storage_bucket: "test".to_string(),
                service_account_path: None,
                service_account_json: None,
                access_token: None,
            },
            apns: ApnsConfig {
                key_id: None,
                team_id: None,
                bundle_id: None,
                voip_key_path: None,
                voip_private_key: None,
            },
            direct_call: DirectCallConfig {
                livekit_url: "https://example.test".to_string(),
                livekit_api_key: "test".to_string(),
                livekit_api_secret: "test".to_string(),
                sim_numbers: crate::config::SimNumbers::default(),
                bulk_dispatch_pool_cap: 7,
                bulk_dispatch_vendor_timeout_secs: 25,
                offline_call_max_secs: 120,
            },
            monnify: MonnifyConfig {
                base_url: "https://sandbox.monnify.test".to_string(),
                api_key: "test".to_string(),
                secret_key: "test".to_string(),
                contract_code: "123456".to_string(),
                source_account_number: None,
            },
        }
    }

    /// Regression test for the production incident where a slow Cloudflare
    /// Images response could push the whole signup-with-image request past
    /// the mobile client's 60s axios timeout: the old code gave each of up
    /// to 4 attempts (1 initial + 3 retries) 30s, worst case ~127s.
    ///
    /// The mock never responds inside the per-attempt timeout, so this
    /// exercises the real reqwest timeout path (not a fast HTTP error
    /// response) — the same path a genuinely slow Cloudflare would hit. This
    /// also covers a second bug found while writing this test: reqwest's
    /// `Display` for a timeout never contains the literal text "timed out"
    /// (that lives on the hidden `source()`), so the old string-matching
    /// `should_retry` check never classified a real timeout as retryable —
    /// one hung attempt would fail immediately, no retries at all. Fixed by
    /// classifying via `e.is_timeout()`/`e.is_connect()` at the point the
    /// reqwest error is still typed, before it's flattened to a String.
    #[tokio::test]
    async fn upload_image_with_retry_fails_well_within_the_mobile_clients_60s_budget() {
        let mock_server = MockServer::start().await;
        Mock::given(method("POST"))
            .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(20)))
            .mount(&mock_server)
            .await;

        let service = CloudflareService::with_base_url_and_timeout(
            test_config(),
            mock_server.uri(),
            Duration::from_secs(10), // production value
        );

        let started = Instant::now();
        let result = service
            .upload_image_with_retry(
                "avatar.jpg",
                Bytes::from_static(b"fake-image-bytes"),
                "image/jpeg",
                ImageOwnerType::User,
                ImageType::Profile,
                None,
                2, // production value used by complete_signup_with_image
            )
            .await;
        let elapsed = started.elapsed();

        assert!(
            result.is_err(),
            "every attempt exceeds the per-attempt timeout, so this must fail, not hang forever"
        );
        assert!(
            elapsed < Duration::from_secs(60),
            "worst-case time-to-failure must stay under the mobile client's 60s request \
             timeout, took {:?} instead",
            elapsed
        );
    }
}

//! Paystack adapter for the BVN resolve identity endpoint.

use async_trait::async_trait;
use kudicall_common::SecretString;
use kudicall_domain::error::DomainError;
use kudicall_domain::kyc::{BvnIdentity, BvnVerificationOutcome, BvnVerifier};
use serde::Deserialize;

/// Paystack credentials and endpoint used by BVN resolution.
pub struct PaystackBvnConfig {
    /// API root, e.g. `https://api.paystack.co`.
    pub base_url: String,
    /// Paystack secret bearer credential.
    pub secret_key: SecretString,
}

/// Resolves BVNs through Paystack without retaining or logging the identifier.
pub struct PaystackBvnVerifier {
    http: reqwest::Client,
    config: PaystackBvnConfig,
}

#[derive(Deserialize)]
struct ResolveEnvelope {
    status: bool,
    data: Option<ResolveData>,
}

#[derive(Deserialize)]
struct ResolveData {
    // Paystack echoes the raw BVN. Deserialize it only to consume the response,
    // then discard it rather than copying it into a domain or database value.
    #[serde(rename = "bvn")]
    _discarded_bvn: String,
    first_name: String,
    middle_name: Option<String>,
    last_name: String,
    dob: String,
    mobile: String,
    formatted_dob: String,
    is_blacklisted: String,
}

impl PaystackBvnVerifier {
    /// Build the verifier with the shared HTTP client and Paystack settings.
    pub fn new(http: reqwest::Client, config: PaystackBvnConfig) -> Self {
        Self { http, config }
    }

    fn base_url(&self) -> &str {
        self.config.base_url.trim_end_matches('/')
    }
}

#[async_trait]
impl BvnVerifier for PaystackBvnVerifier {
    async fn verify(&self, bvn: &str) -> Result<BvnVerificationOutcome, DomainError> {
        let response = self
            .http
            .get(format!("{}/bank/resolve_bvn/{bvn}", self.base_url()))
            .bearer_auth(self.config.secret_key.expose_secret())
            .header("Content-Type", "application/json")
            .send()
            .await
            // A reqwest error may include its URL, which contains the raw BVN.
            // Keep this detail deliberately opaque at every loggable boundary.
            .map_err(|_| DomainError::Storage("Paystack BVN transport failed".to_string()))?;

        let status = response.status();
        if !status.is_success() {
            return Err(DomainError::Storage(format!(
                "Paystack BVN endpoint returned HTTP {status}"
            )));
        }

        let envelope: ResolveEnvelope = response
            .json()
            .await
            .map_err(|_| DomainError::Storage("Paystack BVN response was malformed".to_string()))?;
        if !envelope.status {
            return Ok(BvnVerificationOutcome::Rejected);
        }
        let data = envelope.data.ok_or_else(|| {
            DomainError::Storage("Paystack BVN success response omitted data".to_string())
        })?;

        Ok(BvnVerificationOutcome::Verified(BvnIdentity {
            first_name: data.first_name,
            middle_name: data.middle_name,
            last_name: data.last_name,
            date_of_birth: data.dob,
            mobile: data.mobile,
            formatted_date_of_birth: data.formatted_dob,
            is_blacklisted: data.is_blacklisted,
        }))
    }
}

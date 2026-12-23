//! `MonnifyReconciliationClient`: fetches Monnify's own record of one
//! disbursement, by reference, for reconciliation (P9-02).
//!
//! Endpoint and confirmed response fields, per the design note recorded
//! against P9-02 in `artifacts/PLAN_AND_PROGRESS.md` (Monnify's list
//! endpoint has no verifiable response schema — a JS-rendered Swagger
//! viewer, not scrapable — so reconciliation drives from the ledger's own
//! known references instead): `GET /api/v2/disbursements/single/summary
//! ?reference=`, response body `{amount, reference, status,
//! transactionReference, createdOn, destinationAccountNumber,
//! destinationAccountName, destinationBankCode, destinationBankName}`,
//! wrapped in the same `{requestSuccessful, responseMessage, responseCode,
//! responseBody}` envelope every other Monnify endpoint in this codebase
//! uses ([`MonnifyPayoutProvider`](super::MonnifyPayoutProvider)'s own doc
//! comment).
//!
//! `[Inference]` Monnify's behaviour for a reference it has never heard of
//! is not documented anywhere reachable — the same gap that ruled out the
//! list endpoint applies to this endpoint's error shape too. This client
//! treats an HTTP 404 as "no record" (the conservative reading for a REST
//! resource lookup) and any other non-2xx as a fetch failure. If Monnify's
//! real behaviour is instead a 200 with `requestSuccessful: false` for an
//! unknown reference, this will misreport that case as a failed fetch rather
//! than as `None` — which pages loudly rather than silently misclassifying,
//! the safer of the two wrong guesses. Worth confirming against the sandbox
//! before this job's first live run.

use std::str::FromStr;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use chrono::{DateTime, Duration, Utc};
use kudicall_common::{Clock, Currency, Money, SecretString};
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::port::{FetchedDisbursement, MonnifyDisbursementFetcher};
use kudicall_domain::wallet::service::reconciliation::ProviderStatus;
use rust_decimal::Decimal;
use serde::Deserialize;
use serde_json::value::RawValue;

/// Refresh a token this long before it actually expires. Matches
/// [`MonnifyPayoutProvider`](super::MonnifyPayoutProvider)'s own skew.
const EXPIRY_SKEW_SECONDS: i64 = 60;

/// Monnify credentials and endpoint for the reconciliation read path.
///
/// A separate type from
/// [`MonnifyConfig`](super::MonnifyConfig) even though the fields overlap —
/// matching this codebase's existing split between `PaystackConfig` (charging)
/// and `PaystackReconciliationConfig` (reading), rather than one struct two
/// call sites reach into differently.
pub struct MonnifyReconciliationConfig {
    /// API root, e.g. `https://sandbox.monnify.com`.
    pub base_url: String,
    /// Monnify API key (the Basic-auth username).
    pub api_key: SecretString,
    /// Monnify secret key (the Basic-auth password).
    pub secret_key: SecretString,
}

#[derive(Clone)]
struct CachedToken {
    value: String,
    expires_at: DateTime<Utc>,
}

/// Monnify implementation of [`MonnifyDisbursementFetcher`].
pub struct MonnifyReconciliationClient {
    http: reqwest::Client,
    config: MonnifyReconciliationConfig,
    clock: Arc<dyn Clock>,
    // Never held across an `await` — see `MonnifyPayoutProvider`'s own note
    // on the same pattern.
    token: Mutex<Option<CachedToken>>,
}

#[derive(Deserialize)]
struct MonnifyEnvelope<T> {
    #[serde(rename = "requestSuccessful")]
    request_successful: bool,
    #[serde(rename = "responseMessage")]
    response_message: String,
    #[serde(rename = "responseCode")]
    response_code: String,
    #[serde(rename = "responseBody")]
    response_body: Option<T>,
}

#[derive(Deserialize)]
struct LoginBody {
    #[serde(rename = "accessToken")]
    access_token: String,
    #[serde(rename = "expiresIn")]
    expires_in: i64,
}

#[derive(Deserialize)]
struct DisbursementSummaryBody {
    status: String,
    // Kept as the raw JSON text rather than a numeric type so parsing never
    // passes the amount through an `f64` — the same reasoning as
    // `amount_as_json_number` on the outbound side of this same provider.
    amount: Box<RawValue>,
}

/// Map Monnify's transfer status onto the classifier's normalized view.
/// Mirrors [`MonnifyPayoutProvider`](super::MonnifyPayoutProvider)'s own
/// `parse_status`, restated in [`ProviderStatus`] terms: an unrecognised
/// status is an error rather than a guess, for the same reason.
fn normalize_status(raw: &str) -> Result<ProviderStatus, DomainError> {
    match raw {
        "SUCCESS" | "COMPLETED" => Ok(ProviderStatus::Settled),
        "PENDING" | "IN_PROGRESS" | "OTP_EMAIL_DISPATCH" => Ok(ProviderStatus::Pending),
        "FAILED" | "REVERSED" | "EXPIRED" | "CANCELLED" => Ok(ProviderStatus::Failed),
        other => Err(DomainError::Storage(format!(
            "unrecognised Monnify transfer status: {other}"
        ))),
    }
}

impl MonnifyReconciliationClient {
    /// Build the client.
    pub fn new(
        http: reqwest::Client,
        config: MonnifyReconciliationConfig,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            http,
            config,
            clock,
            token: Mutex::new(None),
        }
    }

    fn base_url(&self) -> &str {
        self.config.base_url.trim_end_matches('/')
    }

    fn cached_token(&self) -> Option<String> {
        let now = self.clock.now();
        let guard = self
            .token
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard
            .as_ref()
            .filter(|token| token.expires_at > now)
            .map(|token| token.value.clone())
    }

    fn store_token(&self, value: String, expires_at: DateTime<Utc>) {
        let mut guard = self
            .token
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = Some(CachedToken { value, expires_at });
    }

    async fn login(&self) -> Result<String, DomainError> {
        let credentials = format!(
            "{}:{}",
            self.config.api_key.expose_secret(),
            self.config.secret_key.expose_secret()
        );
        let encoded = STANDARD.encode(credentials);

        let response = self
            .http
            .post(format!("{}/api/v1/auth/login", self.base_url()))
            .header("Authorization", format!("Basic {encoded}"))
            .send()
            .await
            .map_err(|error| DomainError::Storage(format!("Monnify login transport: {error}")))?;

        let status = response.status();
        let envelope: MonnifyEnvelope<LoginBody> = response.json().await.map_err(|error| {
            DomainError::Storage(format!("Monnify login response ({status}): {error}"))
        })?;

        if !envelope.request_successful {
            return Err(DomainError::Storage(format!(
                "Monnify login refused: {} ({})",
                envelope.response_message, envelope.response_code
            )));
        }

        let body = envelope.response_body.ok_or_else(|| {
            DomainError::Storage("Monnify login succeeded with no token".to_string())
        })?;

        let expires_at =
            self.clock.now() + Duration::seconds(body.expires_in - EXPIRY_SKEW_SECONDS);
        self.store_token(body.access_token.clone(), expires_at);
        Ok(body.access_token)
    }

    async fn token(&self) -> Result<String, DomainError> {
        match self.cached_token() {
            Some(token) => Ok(token),
            None => self.login().await,
        }
    }

    async fn get_summary(
        &self,
        token: &str,
        reference: &str,
    ) -> Result<reqwest::Response, DomainError> {
        self.http
            .get(format!(
                "{}/api/v2/disbursements/single/summary",
                self.base_url()
            ))
            .bearer_auth(token)
            .query(&[("reference", reference)])
            .send()
            .await
            .map_err(|error| {
                DomainError::Storage(format!("Monnify disbursement summary transport: {error}"))
            })
    }
}

#[async_trait]
impl MonnifyDisbursementFetcher for MonnifyReconciliationClient {
    async fn fetch_by_reference(
        &self,
        reference: &str,
    ) -> Result<Option<FetchedDisbursement>, DomainError> {
        let mut response = self.get_summary(&self.token().await?, reference).await?;

        if response.status() == reqwest::StatusCode::UNAUTHORIZED {
            let token = self.login().await?;
            response = self.get_summary(&token, reference).await?;
        }

        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }

        let status = response.status();
        let envelope: MonnifyEnvelope<DisbursementSummaryBody> =
            response.json().await.map_err(|error| {
                DomainError::Storage(format!(
                    "Monnify disbursement summary response ({status}): {error}"
                ))
            })?;

        if !envelope.request_successful {
            return Err(DomainError::Storage(format!(
                "Monnify refused the disbursement summary: {} ({})",
                envelope.response_message, envelope.response_code
            )));
        }

        let body = envelope.response_body.ok_or_else(|| {
            DomainError::Storage("Monnify disbursement summary succeeded with no body".to_string())
        })?;

        let amount_decimal = Decimal::from_str(body.amount.get()).map_err(|error| {
            DomainError::Storage(format!("Monnify disbursement amount unparseable: {error}"))
        })?;
        let amount = Money::new(amount_decimal, Currency::Ngn)?;

        Ok(Some(FetchedDisbursement {
            status: normalize_status(&body.status)?,
            amount,
        }))
    }
}

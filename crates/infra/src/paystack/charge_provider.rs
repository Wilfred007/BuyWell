//! `PaystackChargeClient`: initiates a collection with Paystack (P7-07).

use async_trait::async_trait;
use kudicall_common::SecretString;
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::port::{ChargeAuthorization, ChargeProvider, ChargeRequest};
use serde::{Deserialize, Serialize};

/// Paystack credentials and endpoints.
pub struct PaystackConfig {
    /// API root, e.g. `https://api.paystack.co`.
    pub base_url: String,
    /// The Paystack secret key. Also the webhook HMAC key.
    pub secret_key: SecretString,
    /// Where Paystack sends the payer once checkout finishes — a deep link back
    /// into the mobile app. Cosmetic to correctness: the wallet is credited by
    /// the webhook, not by the payer landing anywhere.
    pub callback_url: String,
}

/// Paystack implementation of [`ChargeProvider`].
///
/// # What legacy did, and why this does not
///
/// The legacy integration (`crates/legacy/src/services/paystack.rs:336`) omits
/// `reference` entirely and lets Paystack invent one. That is precisely why the
/// old webhook could not attribute a payment to a user without trusting the
/// payload's metadata to say so. This client sends **our** reference — the one
/// the funding intent already bound to a user and an amount — and refuses a
/// response that comes back naming anything else.
///
/// Legacy also computed the kobo amount as `amount * 100` on a whole-naira
/// integer, which cannot express 50 kobo. Here the amount comes from
/// `Money::to_minor_units`, which rounds half-up over the full scale.
pub struct PaystackChargeClient {
    http: reqwest::Client,
    config: PaystackConfig,
}

/// Paystack's envelope. `status` is a boolean, not an HTTP status.
#[derive(Deserialize)]
struct PaystackEnvelope<T> {
    status: bool,
    #[serde(default)]
    message: String,
    #[serde(default = "Option::default")]
    data: Option<T>,
}

#[derive(Deserialize)]
struct InitializeData {
    authorization_url: String,
    access_code: String,
    reference: String,
}

#[derive(Serialize)]
struct InitializeRequest<'a> {
    email: &'a str,
    /// Kobo, as a JSON integer. Never a decimal, and never through an `f64`.
    amount: i64,
    currency: &'a str,
    /// Ours. The whole attribution chain hangs off this string.
    reference: &'a str,
    callback_url: &'a str,
}

impl PaystackChargeClient {
    /// Build the client.
    pub fn new(http: reqwest::Client, config: PaystackConfig) -> Self {
        Self { http, config }
    }

    fn base_url(&self) -> &str {
        self.config.base_url.trim_end_matches('/')
    }
}

#[async_trait]
impl ChargeProvider for PaystackChargeClient {
    async fn initiate(&self, request: &ChargeRequest) -> Result<ChargeAuthorization, DomainError> {
        if request.amount.is_zero() || request.amount.is_negative() {
            return Err(DomainError::NonPositiveEntryAmount);
        }
        if request.reference.trim().is_empty() {
            return Err(DomainError::InvalidFundingReference);
        }

        let payload = InitializeRequest {
            email: request.email.as_str(),
            amount: request.amount.to_minor_units(),
            currency: request.amount.currency().code(),
            reference: &request.reference,
            callback_url: &self.config.callback_url,
        };

        let response = self
            .http
            .post(format!("{}/transaction/initialize", self.base_url()))
            .bearer_auth(self.config.secret_key.expose_secret())
            .json(&payload)
            .send()
            .await
            .map_err(|error| {
                // The reference is safe to log — it is ours, and finding the
                // matching intent is the first thing anyone investigating wants.
                // The body is not logged: it is a payment response.
                DomainError::Storage(format!("Paystack initialize transport: {error}"))
            })?;

        let status = response.status();
        let envelope: PaystackEnvelope<InitializeData> =
            response.json().await.map_err(|error| {
                DomainError::Storage(format!("Paystack initialize response ({status}): {error}"))
            })?;

        if !envelope.status {
            return Err(DomainError::Storage(format!(
                "Paystack refused to initialize a charge ({status}): {}",
                envelope.message
            )));
        }

        let data = envelope.data.ok_or_else(|| {
            DomainError::Storage("Paystack reported success with no authorization data".to_string())
        })?;

        // The check that matters. A substituted reference means the eventual
        // webhook names something no funding intent knows about: the payment
        // would arrive, verify, and then be unattributable to any user. Failing
        // here costs a retry; not failing costs a reconciliation investigation
        // with somebody's money sitting in the middle of it.
        if data.reference != request.reference {
            return Err(DomainError::Storage(format!(
                "Paystack echoed reference {} for a charge initiated as {}",
                data.reference, request.reference
            )));
        }

        Ok(ChargeAuthorization::new(
            data.authorization_url,
            data.access_code,
        ))
    }
}

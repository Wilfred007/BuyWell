//! `PaystackReconciliationClient`: fetches Paystack's own transaction list
//! for reconciliation (P9-01).
//!
//! Endpoint shape verified against Paystack's own documentation (context7,
//! `/websites/paystack`, `GET /transaction`) before writing this — not
//! guessed. Query params: `from`/`to` (ISO 8601), `perPage`, `page`. Response:
//! `{status, message, data: [{id, domain, status, reference, amount,
//! gateway_response, paid_at, created_at, channel, currency, ...}], meta}`.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::{Money, SecretString};
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::port::{FetchedTransaction, PaystackTransactionFetcher};
use kudicall_domain::wallet::service::reconciliation::ProviderStatus;
use serde::Deserialize;

/// How many records one page asks for. Paystack's own default and max are
/// both effectively unbounded by this use case's traffic; 100 keeps a
/// reconciliation window to a handful of requests without over-fetching.
const PER_PAGE: u32 = 100;

/// Paystack credentials and endpoint.
pub struct PaystackReconciliationConfig {
    /// API root, e.g. `https://api.paystack.co`.
    pub base_url: String,
    /// The Paystack secret key.
    pub secret_key: SecretString,
}

/// Paystack implementation of [`PaystackTransactionFetcher`].
pub struct PaystackReconciliationClient {
    http: reqwest::Client,
    config: PaystackReconciliationConfig,
}

#[derive(Deserialize)]
struct ListEnvelope {
    status: bool,
    #[serde(default)]
    message: String,
    #[serde(default)]
    data: Vec<RawTransaction>,
    meta: Option<Meta>,
}

#[derive(Deserialize)]
struct Meta {
    /// Present under offset pagination; absent under cursor pagination. Its
    /// presence is exactly what tells this client which scheme this account
    /// is on — nothing in the docs promises one over the other.
    #[serde(rename = "pageCount")]
    page_count: Option<u32>,
}

#[derive(Deserialize)]
struct RawTransaction {
    reference: String,
    status: String,
    /// Kobo, per Paystack's own convention.
    amount: i64,
}

impl PaystackReconciliationClient {
    /// Build the client.
    pub fn new(http: reqwest::Client, config: PaystackReconciliationConfig) -> Self {
        Self { http, config }
    }

    fn base_url(&self) -> &str {
        self.config.base_url.trim_end_matches('/')
    }

    async fn fetch_page(
        &self,
        since: DateTime<Utc>,
        page: u32,
    ) -> Result<ListEnvelope, DomainError> {
        let response = self
            .http
            .get(format!("{}/transaction", self.base_url()))
            .bearer_auth(self.config.secret_key.expose_secret())
            .query(&[
                ("from", since.to_rfc3339()),
                ("perPage", PER_PAGE.to_string()),
                ("page", page.to_string()),
            ])
            .send()
            .await
            .map_err(|error| {
                DomainError::Storage(format!("Paystack transaction list transport: {error}"))
            })?;

        let status = response.status();
        let envelope: ListEnvelope = response.json().await.map_err(|error| {
            DomainError::Storage(format!(
                "Paystack transaction list response ({status}): {error}"
            ))
        })?;

        if !envelope.status {
            return Err(DomainError::Storage(format!(
                "Paystack refused to list transactions ({status}): {}",
                envelope.message
            )));
        }
        Ok(envelope)
    }
}

/// Map Paystack's own `success`/`failed`/`abandoned` into the normalized
/// [`ProviderStatus`] the classifier understands. `abandoned` (the payer
/// left checkout) is terminal, same as `failed` — neither will ever
/// complete, which is exactly what [`ProviderStatus::Failed`] means here.
fn normalize_status(raw: &str) -> ProviderStatus {
    match raw {
        "success" => ProviderStatus::Settled,
        "failed" | "abandoned" => ProviderStatus::Failed,
        // Anything else (a status Paystack adds later) is treated as still
        // in flight rather than silently dropped or misclassified as a
        // settlement — the safer of the two wrong guesses.
        _ => ProviderStatus::Pending,
    }
}

#[async_trait]
impl PaystackTransactionFetcher for PaystackReconciliationClient {
    async fn list_since(
        &self,
        since: DateTime<Utc>,
    ) -> Result<Vec<FetchedTransaction>, DomainError> {
        let mut found = Vec::new();
        let mut page = 1;

        loop {
            let envelope = self.fetch_page(since, page).await?;
            let returned = envelope.data.len();

            for raw in envelope.data {
                found.push(FetchedTransaction {
                    reference: raw.reference,
                    status: normalize_status(&raw.status),
                    amount: Money::from_minor_units(raw.amount, kudicall_common::Currency::Ngn),
                });
            }

            let page_count = envelope.meta.and_then(|meta| meta.page_count);
            let more_pages = match page_count {
                Some(total) => page < total,
                // No page count in the response (cursor pagination, or no
                // `meta` at all) — fall back to "did this page come back
                // full": a short page is the last one.
                None => returned as u32 == PER_PAGE,
            };
            if !more_pages {
                break;
            }
            page += 1;
        }

        Ok(found)
    }
}

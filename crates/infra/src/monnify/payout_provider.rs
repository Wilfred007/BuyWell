//! `MonnifyPayoutProvider`: sends payout instructions to Monnify (P7-06).

use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use base64::engine::general_purpose::STANDARD;
use base64::Engine as _;
use chrono::{DateTime, Duration, Utc};
use kudicall_common::{Clock, Currency, Money, SecretString};
use kudicall_domain::error::DomainError;
use kudicall_domain::wallet::port::{PayoutAcknowledgement, PayoutProvider, PayoutStatus};
use kudicall_domain::wallet::service::withdrawal::PayoutInstruction;
use serde::Deserialize;
use serde::Serialize;
use serde_json::value::RawValue;

/// Refresh a token this long before it actually expires.
///
/// A token that expires mid-flight costs a retry; refreshing slightly early
/// costs nothing.
const EXPIRY_SKEW_SECONDS: i64 = 60;

/// What appears on the recipient's statement.
const NARRATION: &str = "KudiCall withdrawal";

/// Monnify credentials and endpoint.
///
/// Both secrets are [`SecretString`], so neither can reach a log through
/// `Debug`.
pub struct MonnifyConfig {
    /// API root, e.g. `https://sandbox.monnify.com`.
    pub base_url: String,
    /// Monnify API key (the Basic-auth username).
    pub api_key: SecretString,
    /// Monnify secret key (the Basic-auth password).
    pub secret_key: SecretString,
    /// The disbursement wallet payouts are funded from.
    pub source_account_number: String,
}

/// A bearer token and the instant it stops being usable.
#[derive(Clone)]
struct CachedToken {
    value: String,
    expires_at: DateTime<Utc>,
}

/// Monnify implementation of [`PayoutProvider`].
///
/// # Where this is called from
///
/// The outbox worker, **after** the transaction that debited the wallet has
/// committed — never inside it.
///
/// # Idempotency
///
/// The instruction's idempotency key is sent as Monnify's `reference` on
/// **every** attempt, retries included. A transport error is not proof the
/// payout did not happen, and the reference is what makes finding out cheaper
/// than paying twice.
pub struct MonnifyPayoutProvider {
    http: reqwest::Client,
    config: MonnifyConfig,
    clock: Arc<dyn Clock>,
    // A plain `Mutex`, never held across an `await`: the token is read and
    // dropped, the login happens unlocked, and the result is written back. Two
    // callers racing a refresh cost one extra login, which is cheaper than an
    // async lock held across a network round trip.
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
struct DisbursementBody {
    reference: String,
    status: String,
}

#[derive(Serialize)]
struct DisbursementRequest<'a> {
    // Pre-rendered so the amount never becomes an f64 on its way out. See
    // `amount_as_json_number`.
    amount: &'a RawValue,
    reference: String,
    narration: &'a str,
    #[serde(rename = "destinationBankCode")]
    destination_bank_code: &'a str,
    #[serde(rename = "destinationAccountNumber")]
    destination_account_number: &'a str,
    currency: &'a str,
    #[serde(rename = "sourceAccountNumber")]
    source_account_number: &'a str,
    // Monnify settles asynchronously and reports the outcome by webhook. The
    // synchronous alternative would hold a request open across a bank transfer.
    #[serde(rename = "async")]
    is_async: bool,
}

/// Render a money amount as a JSON number with exactly two decimal places.
///
/// The trip through minor units is the point: `Money::to_minor_units` rounds
/// half-up, and the string is then assembled from an integer. Serialising a
/// `Decimal` into JSON would go through an `f64` in most encoders, which is the
/// exact defect the ledger exists to avoid — a naira amount that arrives as
/// `4999.999999999999`.
fn amount_as_json_number(amount: Money) -> Result<Box<RawValue>, DomainError> {
    if amount.is_zero() || amount.is_negative() {
        return Err(DomainError::NonPositiveEntryAmount);
    }

    let minor = amount.to_minor_units();
    let major = minor / 100;
    let remainder = minor % 100;
    let rendered = format!("{major}.{remainder:02}");

    RawValue::from_string(rendered)
        .map_err(|error| DomainError::Storage(format!("could not render payout amount: {error}")))
}

/// Map Monnify's transfer status onto the domain's view.
///
/// An unrecognised status is an error rather than a guess. Treating an unknown
/// state as `Accepted` would tell the ledger a payout is in flight when it may
/// have been rejected; treating it as `Rejected` would invite a compensating
/// entry for money that did leave.
fn parse_status(raw: &str) -> Result<PayoutStatus, DomainError> {
    match raw {
        "SUCCESS" | "COMPLETED" => Ok(PayoutStatus::Settled),
        // Monnify has taken the instruction. The money has not arrived, and a
        // webhook decides — treating this as success is how a failed payout
        // gets recorded as delivered.
        "PENDING" | "IN_PROGRESS" | "OTP_EMAIL_DISPATCH" => Ok(PayoutStatus::Accepted),
        "FAILED" | "REVERSED" | "EXPIRED" | "CANCELLED" => Ok(PayoutStatus::Rejected),
        other => Err(DomainError::Storage(format!(
            "unrecognised Monnify transfer status: {other}"
        ))),
    }
}

impl MonnifyPayoutProvider {
    /// Build the provider.
    pub fn new(http: reqwest::Client, config: MonnifyConfig, clock: Arc<dyn Clock>) -> Self {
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

    /// A currently-valid cached token, if there is one.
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

    /// Fetch a fresh bearer token and cache it.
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

    /// The token to use, from cache when possible.
    async fn token(&self) -> Result<String, DomainError> {
        match self.cached_token() {
            Some(token) => Ok(token),
            None => self.login().await,
        }
    }

    /// One POST to the disbursement endpoint.
    async fn post_disbursement(
        &self,
        token: &str,
        body: &DisbursementRequest<'_>,
    ) -> Result<reqwest::Response, DomainError> {
        self.http
            .post(format!("{}/api/v2/disbursements/single", self.base_url()))
            .bearer_auth(token)
            .json(body)
            .send()
            .await
            .map_err(|error| DomainError::Storage(format!("Monnify transfer transport: {error}")))
    }
}

#[async_trait]
impl PayoutProvider for MonnifyPayoutProvider {
    async fn dispatch(
        &self,
        instruction: &PayoutInstruction,
    ) -> Result<PayoutAcknowledgement, DomainError> {
        let amount = instruction.amount();
        if amount.currency() != Currency::Ngn {
            // Monnify disburses naira. Sending anything else would be a silent
            // currency substitution at the last possible moment.
            return Err(DomainError::CurrencyMismatch {
                left: amount.currency(),
                right: Currency::Ngn,
            });
        }

        let rendered_amount = amount_as_json_number(amount)?;
        let destination = instruction.destination();
        let body = DisbursementRequest {
            amount: &rendered_amount,
            // Our idempotency key is Monnify's reference, on every attempt.
            reference: instruction.idempotency_key().as_uuid().to_string(),
            narration: NARRATION,
            destination_bank_code: destination.bank_code(),
            destination_account_number: destination.account_number(),
            currency: amount.currency().code(),
            source_account_number: &self.config.source_account_number,
            is_async: true,
        };

        let mut response = self.post_disbursement(&self.token().await?, &body).await?;

        // A cached token can be rejected early — revoked, or expired against a
        // clock that disagrees with ours. One forced re-login and one retry,
        // with the same reference, so the retry cannot become a second payout.
        if response.status() == reqwest::StatusCode::UNAUTHORIZED {
            let token = self.login().await?;
            response = self.post_disbursement(&token, &body).await?;
        }

        let status = response.status();
        let envelope: MonnifyEnvelope<DisbursementBody> =
            response.json().await.map_err(|error| {
                DomainError::Storage(format!("Monnify transfer response ({status}): {error}"))
            })?;

        if !envelope.request_successful {
            return Err(DomainError::Storage(format!(
                "Monnify refused the transfer: {} ({})",
                envelope.response_message, envelope.response_code
            )));
        }

        let acknowledged = envelope.response_body.ok_or_else(|| {
            DomainError::Storage("Monnify accepted the transfer with no body".to_string())
        })?;

        Ok(PayoutAcknowledgement::new(
            acknowledged.reference,
            parse_status(&acknowledged.status)?,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;
    use std::str::FromStr;

    fn naira(amount: &str) -> Money {
        Money::new(
            Decimal::from_str(amount).expect("test amount parses"),
            Currency::Ngn,
        )
        .expect("test amount is within the scale bound")
    }

    #[test]
    fn an_amount_renders_as_a_two_decimal_json_number() {
        assert_eq!(
            amount_as_json_number(naira("5000.0000"))
                .expect("renders")
                .get(),
            "5000.00"
        );
        assert_eq!(
            amount_as_json_number(naira("0.0100"))
                .expect("renders")
                .get(),
            "0.01"
        );
    }

    #[test]
    fn sub_kobo_precision_rounds_half_up_rather_than_truncating() {
        // The historical bug was `(x * 100.0) as i64`, which truncates. Half-up
        // is what `Money::to_minor_units` promises and what the recipient is
        // owed.
        assert_eq!(
            amount_as_json_number(naira("1234.5650"))
                .expect("renders")
                .get(),
            "1234.57"
        );
    }

    #[test]
    fn a_non_positive_amount_is_refused_before_it_reaches_the_provider() {
        assert!(matches!(
            amount_as_json_number(Money::zero(Currency::Ngn)),
            Err(DomainError::NonPositiveEntryAmount)
        ));
    }

    #[test]
    fn accepted_is_not_settled() {
        assert_eq!(
            parse_status("PENDING").expect("known"),
            PayoutStatus::Accepted
        );
        assert_eq!(
            parse_status("SUCCESS").expect("known"),
            PayoutStatus::Settled
        );
        assert_eq!(
            parse_status("FAILED").expect("known"),
            PayoutStatus::Rejected
        );
    }

    #[test]
    fn an_unknown_status_is_an_error_not_a_guess() {
        assert!(parse_status("SOMETHING_NEW").is_err());
    }
}

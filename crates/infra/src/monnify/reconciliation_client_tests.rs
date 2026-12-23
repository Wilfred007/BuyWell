//! Tests for `MonnifyReconciliationClient` (P9-02), against `wiremock`.
//!
//! No provider sandbox is ever called from a test.

use std::sync::Arc;

use chrono::{TimeZone, Utc};
use kudicall_common::{SecretString, TestClock};
use kudicall_domain::wallet::port::MonnifyDisbursementFetcher;
use kudicall_domain::wallet::service::reconciliation::ProviderStatus;
use rust_decimal::Decimal;
use serde_json::json;
use std::str::FromStr;
use wiremock::matchers::{header, method, path, query_param};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{MonnifyReconciliationClient, MonnifyReconciliationConfig};

fn clock() -> Arc<TestClock> {
    Arc::new(TestClock::new(
        Utc.with_ymd_and_hms(2026, 8, 16, 12, 0, 0)
            .single()
            .expect("fixed test instant is unambiguous"),
    ))
}

fn client(server: &MockServer, clock: Arc<TestClock>) -> MonnifyReconciliationClient {
    MonnifyReconciliationClient::new(
        reqwest::Client::new(),
        MonnifyReconciliationConfig {
            base_url: server.uri(),
            api_key: SecretString::new("test-api-key"),
            secret_key: SecretString::new("test-secret-key"),
        },
        clock,
    )
}

fn login_response(token: &str, expires_in: i64) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "requestSuccessful": true,
        "responseMessage": "success",
        "responseCode": "0",
        "responseBody": {"accessToken": token, "expiresIn": expires_in},
    }))
}

fn summary_response(status: &str, amount: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_string(format!(
        r#"{{"requestSuccessful":true,"responseMessage":"success","responseCode":"0",
            "responseBody":{{"amount":{amount},"reference":"REF-1","status":"{status}",
            "transactionReference":"TXN-1"}}}}"#
    ))
}

async fn mount_login(server: &MockServer, token: &str, expires_in: i64, expect: u64) {
    Mock::given(method("POST"))
        .and(path("/api/v1/auth/login"))
        .and(header(
            "Authorization",
            "Basic dGVzdC1hcGkta2V5OnRlc3Qtc2VjcmV0LWtleQ==",
        ))
        .respond_with(login_response(token, expires_in))
        .expect(expect)
        .mount(server)
        .await;
}

#[tokio::test]
async fn a_settled_disbursement_is_reported_settled_with_its_amount() {
    let server = MockServer::start().await;
    mount_login(&server, "token-1", 3600, 1).await;
    Mock::given(method("GET"))
        .and(path("/api/v2/disbursements/single/summary"))
        .and(query_param("reference", "REF-1"))
        .and(header("Authorization", "Bearer token-1"))
        .respond_with(summary_response("SUCCESS", "5000.00"))
        .expect(1)
        .mount(&server)
        .await;

    let found = client(&server, clock())
        .fetch_by_reference("REF-1")
        .await
        .expect("fetch")
        .expect("Monnify has a record");

    assert_eq!(found.status, ProviderStatus::Settled);
    assert_eq!(
        found.amount.amount(),
        Decimal::from_str("5000.00").expect("parses")
    );
}

#[tokio::test]
async fn a_reference_monnify_never_heard_of_is_none_not_an_error() {
    let server = MockServer::start().await;
    mount_login(&server, "token-1", 3600, 1).await;
    Mock::given(method("GET"))
        .and(path("/api/v2/disbursements/single/summary"))
        .respond_with(ResponseTemplate::new(404).set_body_string("not found"))
        .expect(1)
        .mount(&server)
        .await;

    let found = client(&server, clock())
        .fetch_by_reference("REF-UNKNOWN")
        .await
        .expect("a 404 is not a transport failure");

    assert!(
        found.is_none(),
        "Monnify never originates a disbursement we did not dispatch, so a 404 means our own \
         dispatch never reached them, not a legitimate settlement to report"
    );
}

#[tokio::test]
async fn pending_and_failed_normalize_correctly() {
    for (raw, expected) in [
        ("PENDING", ProviderStatus::Pending),
        ("IN_PROGRESS", ProviderStatus::Pending),
        ("FAILED", ProviderStatus::Failed),
        ("REVERSED", ProviderStatus::Failed),
    ] {
        let server = MockServer::start().await;
        mount_login(&server, "token-1", 3600, 1).await;
        Mock::given(method("GET"))
            .and(path("/api/v2/disbursements/single/summary"))
            .respond_with(summary_response(raw, "100.00"))
            .mount(&server)
            .await;

        let found = client(&server, clock())
            .fetch_by_reference("REF-1")
            .await
            .expect("fetch")
            .expect("Monnify has a record");
        assert_eq!(found.status, expected, "status {raw} normalized wrong");
    }
}

#[tokio::test]
async fn an_unfamiliar_status_is_an_error_rather_than_a_guess() {
    let server = MockServer::start().await;
    mount_login(&server, "token-1", 3600, 1).await;
    Mock::given(method("GET"))
        .and(path("/api/v2/disbursements/single/summary"))
        .respond_with(summary_response("SOME_NEW_STATE", "100.00"))
        .mount(&server)
        .await;

    client(&server, clock())
        .fetch_by_reference("REF-1")
        .await
        .expect_err("an unrecognised status must not be interpreted");
}

#[tokio::test]
async fn a_refused_lookup_is_an_error() {
    let server = MockServer::start().await;
    mount_login(&server, "token-1", 3600, 1).await;
    Mock::given(method("GET"))
        .and(path("/api/v2/disbursements/single/summary"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "requestSuccessful": false,
            "responseMessage": "Invalid reference format",
            "responseCode": "D01",
            "responseBody": null,
        })))
        .mount(&server)
        .await;

    client(&server, clock())
        .fetch_by_reference("REF-1")
        .await
        .expect_err("a refusal is not proof of absence");
}

#[tokio::test]
async fn a_provider_five_hundred_is_an_error_not_a_none() {
    let server = MockServer::start().await;
    mount_login(&server, "token-1", 3600, 1).await;
    Mock::given(method("GET"))
        .and(path("/api/v2/disbursements/single/summary"))
        .respond_with(ResponseTemplate::new(500).set_body_string("upstream unavailable"))
        .mount(&server)
        .await;

    // A transport failure must surface as an error, never as "Monnify has no
    // record" — a reconciliation pass that cannot ask must not report a
    // healthy result.
    client(&server, clock())
        .fetch_by_reference("REF-1")
        .await
        .expect_err("a provider failure must surface");
}

#[tokio::test]
async fn a_rejected_token_triggers_one_relogin_and_one_retry() {
    let server = MockServer::start().await;
    mount_login(&server, "token-1", 3600, 2).await;

    Mock::given(method("GET"))
        .and(path("/api/v2/disbursements/single/summary"))
        .respond_with(ResponseTemplate::new(401).set_body_string("token rejected"))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/api/v2/disbursements/single/summary"))
        .respond_with(summary_response("PENDING", "100.00"))
        .expect(1)
        .mount(&server)
        .await;

    client(&server, clock())
        .fetch_by_reference("REF-1")
        .await
        .expect("the retry succeeds");
}

#[tokio::test]
async fn the_token_is_reused_across_fetches() {
    let server = MockServer::start().await;
    mount_login(&server, "token-1", 3600, 1).await;
    Mock::given(method("GET"))
        .and(path("/api/v2/disbursements/single/summary"))
        .respond_with(summary_response("PENDING", "100.00"))
        .expect(2)
        .mount(&server)
        .await;

    let client = client(&server, clock());
    for _ in 0..2 {
        client.fetch_by_reference("REF-1").await.expect("fetch");
    }
    // The login mock's `.expect(1)` is the assertion.
}

//! Tests for `PaystackReconciliationClient` (P9-01), against `wiremock`.
//!
//! What is asserted is the part that costs money when it is wrong: kobo is
//! converted to naira exactly (never through `f64`), and every one of
//! Paystack's own status strings maps to the right normalized bucket.

use kudicall_common::{Currency, Money, SecretString};
use kudicall_domain::wallet::port::PaystackTransactionFetcher;
use kudicall_domain::wallet::service::reconciliation::ProviderStatus;
use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{PaystackReconciliationClient, PaystackReconciliationConfig};

fn client(server: &MockServer) -> PaystackReconciliationClient {
    PaystackReconciliationClient::new(
        reqwest::Client::new(),
        PaystackReconciliationConfig {
            base_url: server.uri(),
            secret_key: SecretString::validated(
                "PAYSTACK_SECRET_KEY",
                "a-throwaway-paystack-key-1234567",
            )
            .expect("a valid test secret"),
        },
    )
}

fn since() -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::from_timestamp(1_786_000_000, 0).expect("a valid instant")
}

#[tokio::test]
async fn a_successful_transaction_is_settled_with_naira_never_kobo() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/transaction"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": true,
            "message": "Transactions retrieved",
            "data": [{
                "reference": "T1",
                "status": "success",
                "amount": 500_000,
            }],
            "meta": { "pageCount": 1 },
        })))
        .mount(&server)
        .await;

    let found = client(&server).list_since(since()).await.unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].reference, "T1");
    assert_eq!(found[0].status, ProviderStatus::Settled);
    assert_eq!(
        found[0].amount,
        Money::new(rust_decimal::dec!(5000), Currency::Ngn).unwrap()
    );
}

#[tokio::test]
async fn failed_and_abandoned_both_normalize_to_failed() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/transaction"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": true,
            "message": "Transactions retrieved",
            "data": [
                { "reference": "T2", "status": "failed", "amount": 10_000 },
                { "reference": "T3", "status": "abandoned", "amount": 20_000 },
            ],
            "meta": { "pageCount": 1 },
        })))
        .mount(&server)
        .await;

    let found = client(&server).list_since(since()).await.unwrap();
    assert_eq!(found.len(), 2);
    assert!(found.iter().all(|t| t.status == ProviderStatus::Failed));
}

#[tokio::test]
async fn an_unrecognised_status_is_treated_as_pending_not_dropped_or_settled() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/transaction"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": true,
            "message": "Transactions retrieved",
            "data": [{ "reference": "T4", "status": "queued", "amount": 10_000 }],
            "meta": { "pageCount": 1 },
        })))
        .mount(&server)
        .await;

    let found = client(&server).list_since(since()).await.unwrap();
    assert_eq!(found[0].status, ProviderStatus::Pending);
}

#[tokio::test]
async fn a_provider_refusal_is_a_storage_error_not_an_empty_list() {
    // An empty `Vec` here would make the caller conclude the ledger is
    // healthy when the truth is the check never ran.
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/transaction"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": false,
            "message": "Invalid key",
            "data": [],
        })))
        .mount(&server)
        .await;

    let result = client(&server).list_since(since()).await;
    assert!(result.is_err());
}

#[tokio::test]
async fn pagination_follows_page_count_to_completion() {
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path("/transaction"))
        .and(wiremock::matchers::query_param("page", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": true,
            "message": "ok",
            "data": [{ "reference": "P1", "status": "success", "amount": 10_000 }],
            "meta": { "pageCount": 2 },
        })))
        .mount(&server)
        .await;
    Mock::given(method("GET"))
        .and(path("/transaction"))
        .and(wiremock::matchers::query_param("page", "2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": true,
            "message": "ok",
            "data": [{ "reference": "P2", "status": "success", "amount": 20_000 }],
            "meta": { "pageCount": 2 },
        })))
        .mount(&server)
        .await;

    let found = client(&server).list_since(since()).await.unwrap();
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].reference, "P1");
    assert_eq!(found[1].reference, "P2");
}

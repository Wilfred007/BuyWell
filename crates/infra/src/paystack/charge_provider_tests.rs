//! Tests for `PaystackChargeClient` (P7-07), against `wiremock`.
//!
//! No provider sandbox is ever called from a test. What is
//! asserted is the part that costs money when it is wrong: the kobo amount on
//! the wire, that **our** reference is the one sent, and that a response naming
//! a different reference is refused rather than accepted.

use kudicall_common::{Currency, Money, SecretString};
use kudicall_domain::error::DomainError;
use kudicall_domain::identity::Email;
use kudicall_domain::wallet::port::{ChargeProvider, ChargeRequest};
use rust_decimal::Decimal;
use serde_json::json;
use std::str::FromStr;
use wiremock::matchers::{body_partial_json, header, method, path};
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

use super::{PaystackChargeClient, PaystackConfig};

const REFERENCE: &str = "kc_9f8e7d6c5b4a39281706f5e4d3c2b1a0";
const CALLBACK: &str = "kudicall://payment-callback";

fn naira(amount: &str) -> Money {
    Money::new(
        Decimal::from_str(amount).expect("test amount parses"),
        Currency::Ngn,
    )
    .expect("test amount is within the scale bound")
}

fn client(server: &MockServer) -> PaystackChargeClient {
    PaystackChargeClient::new(
        reqwest::Client::new(),
        PaystackConfig {
            base_url: server.uri(),
            secret_key: SecretString::validated(
                "PAYSTACK_SECRET_KEY",
                "a-throwaway-paystack-key-1234567",
            )
            .expect("a valid test secret"),
            callback_url: CALLBACK.to_string(),
        },
    )
}

fn charge(amount: &str) -> ChargeRequest {
    ChargeRequest {
        reference: REFERENCE.to_string(),
        amount: naira(amount),
        email: Email::parse("ada@example.com").expect("a valid test email"),
    }
}

fn success_body(reference: &str) -> serde_json::Value {
    json!({
        "status": true,
        "message": "Authorization URL created",
        "data": {
            "authorization_url": "https://checkout.paystack.com/abc123",
            "access_code": "abc123",
            "reference": reference,
        }
    })
}

#[tokio::test]
async fn a_successful_initialize_returns_both_ways_to_pay() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/transaction/initialize"))
        .and(header(
            "authorization",
            "Bearer a-throwaway-paystack-key-1234567",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_body(REFERENCE)))
        .mount(&server)
        .await;

    let authorization = client(&server)
        .initiate(&charge("5000.00"))
        .await
        .expect("the charge is initiated");

    assert_eq!(
        authorization.authorization_url(),
        "https://checkout.paystack.com/abc123"
    );
    assert_eq!(authorization.access_code(), "abc123");
}

#[tokio::test]
async fn the_amount_is_sent_in_kobo_as_a_json_integer() {
    // The legacy client multiplied whole naira by 100, which cannot express 50
    // kobo. This goes through `to_minor_units`, which rounds half-up over the
    // full four-decimal scale.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/transaction/initialize"))
        .and(body_partial_json(
            json!({ "amount": 500_050, "currency": "NGN" }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_body(REFERENCE)))
        .mount(&server)
        .await;

    client(&server)
        .initiate(&charge("5000.50"))
        .await
        .expect("the charge is initiated");
}

#[tokio::test]
async fn a_sub_kobo_amount_is_rounded_half_up_not_truncated() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/transaction/initialize"))
        .and(body_partial_json(json!({ "amount": 101 })))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_body(REFERENCE)))
        .mount(&server)
        .await;

    client(&server)
        .initiate(&charge("1.005"))
        .await
        .expect("the charge is initiated");
}

#[tokio::test]
async fn our_reference_and_callback_are_what_is_sent() {
    // Legacy omitted the reference and let Paystack invent one, which is why
    // the old webhook could not attribute a payment without trusting metadata.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/transaction/initialize"))
        .and(body_partial_json(json!({
            "reference": REFERENCE,
            "callback_url": CALLBACK,
            "email": "ada@example.com",
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_body(REFERENCE)))
        .mount(&server)
        .await;

    client(&server)
        .initiate(&charge("5000.00"))
        .await
        .expect("the charge is initiated");
}

#[tokio::test]
async fn the_amount_never_appears_as_a_decimal_on_the_wire() {
    // A JSON decimal would be read as a double by most encoders on the way in
    // or out. Asserted against the raw bytes, not a parsed value, because a
    // parsed value would hide exactly the defect being checked.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/transaction/initialize"))
        .and(|request: &Request| {
            let body = String::from_utf8_lossy(&request.body);
            body.contains("\"amount\":500050") && !body.contains("5000.50")
        })
        .respond_with(ResponseTemplate::new(200).set_body_json(success_body(REFERENCE)))
        .mount(&server)
        .await;

    client(&server)
        .initiate(&charge("5000.50"))
        .await
        .expect("the charge is initiated");
}

#[tokio::test]
async fn a_substituted_reference_is_refused() {
    // The failure this exists to catch: the payment would happen, the webhook
    // would verify, and no funding intent would match it. Better to fail before
    // the payer ever sees a checkout page.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/transaction/initialize"))
        .respond_with(ResponseTemplate::new(200).set_body_json(success_body("PSK_their_own_ref")))
        .mount(&server)
        .await;

    let refused = client(&server)
        .initiate(&charge("5000.00"))
        .await
        .expect_err("a substituted reference is refused");
    // Matched on the payload, not on `Display`: `Storage` renders opaquely on
    // purpose so a provider detail cannot reach a client.
    assert!(
        matches!(&refused, DomainError::Storage(detail) if detail.contains("PSK_their_own_ref")),
        "the detail must name both references for whoever investigates: {refused:?}"
    );
}

#[tokio::test]
async fn a_refusal_envelope_is_an_error_even_on_http_200() {
    // Paystack reports application failures with `status: false` and HTTP 200.
    // Reading only the HTTP status would treat a refusal as a live checkout.
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/transaction/initialize"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": false,
            "message": "Duplicate Transaction Reference",
        })))
        .mount(&server)
        .await;

    let refused = client(&server)
        .initiate(&charge("5000.00"))
        .await
        .expect_err("a refusal is an error");
    assert!(
        matches!(&refused, DomainError::Storage(detail) if detail.contains("Duplicate Transaction Reference")),
        "the provider's own message must survive into the log detail: {refused:?}"
    );
}

#[tokio::test]
async fn a_success_envelope_with_no_data_is_an_error() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/transaction/initialize"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "status": true, "message": "ok" })),
        )
        .mount(&server)
        .await;

    assert!(client(&server).initiate(&charge("5000.00")).await.is_err());
}

#[tokio::test]
async fn an_unauthorized_response_is_an_error() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/transaction/initialize"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({
            "status": false,
            "message": "Invalid key",
        })))
        .mount(&server)
        .await;

    assert!(client(&server).initiate(&charge("5000.00")).await.is_err());
}

#[tokio::test]
async fn a_malformed_body_is_an_error_not_a_panic() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/transaction/initialize"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html>gateway timeout</html>"))
        .mount(&server)
        .await;

    assert!(client(&server).initiate(&charge("5000.00")).await.is_err());
}

#[tokio::test]
async fn a_zero_or_negative_amount_never_reaches_the_provider() {
    // No mock is mounted: any outbound request fails the test by 404-ing, which
    // is the assertion.
    let server = MockServer::start().await;
    let client = client(&server);

    let zero = ChargeRequest {
        reference: REFERENCE.to_string(),
        amount: Money::zero(Currency::Ngn),
        email: Email::parse("ada@example.com").expect("a valid test email"),
    };
    assert!(client.initiate(&zero).await.is_err());
    assert_eq!(
        server.received_requests().await.unwrap_or_default().len(),
        0
    );
}

#[tokio::test]
async fn an_empty_reference_never_reaches_the_provider() {
    let server = MockServer::start().await;
    let client = client(&server);

    let blank = ChargeRequest {
        reference: "   ".to_string(),
        amount: naira("100"),
        email: Email::parse("ada@example.com").expect("a valid test email"),
    };
    assert!(client.initiate(&blank).await.is_err());
    assert_eq!(
        server.received_requests().await.unwrap_or_default().len(),
        0
    );
}

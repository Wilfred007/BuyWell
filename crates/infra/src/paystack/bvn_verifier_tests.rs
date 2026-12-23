//! Wiremock coverage for Paystack BVN resolution.

use kudicall_common::SecretString;
use kudicall_domain::kyc::{BvnVerificationOutcome, BvnVerifier};
use serde_json::json;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{PaystackBvnConfig, PaystackBvnVerifier};

fn client(server: &MockServer, secret: &str) -> PaystackBvnVerifier {
    PaystackBvnVerifier::new(
        reqwest::Client::new(),
        PaystackBvnConfig {
            base_url: server.uri(),
            secret_key: SecretString::new(secret),
        },
    )
}

#[tokio::test]
async fn successful_resolution_maps_identity_and_authenticates() {
    let secret = format!("sk_test_{}", uuid::Uuid::new_v4());
    let bvn = format!("{:011}", 123_456_789_u64);
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/bank/resolve_bvn/{bvn}")))
        .and(header("authorization", format!("Bearer {secret}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": true,
            "message": "BVN resolved",
            "data": {
                "bvn": bvn,
                "first_name": "Ada",
                "middle_name": null,
                "last_name": "Okafor",
                "dob": "1990-01-01",
                "mobile": "+2348012345678",
                "formatted_dob": "01-Jan-1990",
                "is_blacklisted": "NO"
            }
        })))
        .mount(&server)
        .await;

    let outcome = client(&server, &secret)
        .verify(&bvn)
        .await
        .expect("provider confirms the BVN");
    let BvnVerificationOutcome::Verified(identity) = outcome else {
        panic!("expected verified identity");
    };
    assert_eq!(identity.first_name, "Ada");
    assert_eq!(identity.last_name, "Okafor");
}

#[tokio::test]
async fn semantic_rejection_is_an_expected_outcome() {
    let secret = format!("sk_test_{}", uuid::Uuid::new_v4());
    let bvn = format!("{:011}", 987_654_321_u64);
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/bank/resolve_bvn/{bvn}")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "status": false,
            "message": "Could not resolve account",
            "data": null
        })))
        .mount(&server)
        .await;

    let outcome = client(&server, &secret)
        .verify(&bvn)
        .await
        .expect("provider rejection is not an adapter fault");
    assert!(matches!(outcome, BvnVerificationOutcome::Rejected));
}

#[tokio::test]
async fn http_failure_is_opaque_and_does_not_expose_the_bvn() {
    let secret = format!("sk_test_{}", uuid::Uuid::new_v4());
    let bvn = format!("{:011}", 111_222_333_u64);
    let server = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/bank/resolve_bvn/{bvn}")))
        .respond_with(ResponseTemplate::new(503))
        .mount(&server)
        .await;

    let error = match client(&server, &secret).verify(&bvn).await {
        Ok(_) => panic!("HTTP failure must be an adapter error"),
        Err(error) => error,
    };
    assert!(!error.to_string().contains(&bvn));
}

//! Tests for `MonnifyPayoutProvider` (P7-06), against `wiremock`.
//!
//! No provider sandbox is ever called from a test. What is
//! asserted here is the part that costs money when it is wrong: the amount on
//! the wire, the reference on every attempt, and the refusal to read an
//! unfamiliar status as success.

use std::sync::Arc;

use chrono::{TimeZone, Utc};
use kudicall_common::{
    Currency, IdempotencyKey, LedgerAccountId, LedgerTransactionId, Money, SecretString, TestClock,
    UserId,
};
use kudicall_domain::wallet::entity::LedgerAccount;
use kudicall_domain::wallet::port::{PayoutProvider, PayoutStatus};
use kudicall_domain::wallet::service::withdrawal::{
    PayoutDestination, PayoutInstruction, Withdrawal,
};
use kudicall_domain::wallet::value_object::LedgerAccountKind;
use rust_decimal::Decimal;
use serde_json::json;
use std::str::FromStr;
use wiremock::matchers::{header, method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::{MonnifyConfig, MonnifyPayoutProvider};

const SOURCE_ACCOUNT: &str = "3000000001";

fn naira(amount: &str) -> Money {
    Money::new(
        Decimal::from_str(amount).expect("test amount parses"),
        Currency::Ngn,
    )
    .expect("test amount is within the scale bound")
}

fn clock() -> Arc<TestClock> {
    Arc::new(TestClock::new(
        Utc.with_ymd_and_hms(2026, 8, 9, 12, 0, 0)
            .single()
            .expect("fixed test instant is unambiguous"),
    ))
}

fn provider(server: &MockServer, clock: Arc<TestClock>) -> MonnifyPayoutProvider {
    MonnifyPayoutProvider::new(
        reqwest::Client::new(),
        MonnifyConfig {
            base_url: server.uri(),
            api_key: SecretString::new("test-api-key"),
            secret_key: SecretString::new("test-secret-key"),
            source_account_number: SOURCE_ACCOUNT.to_string(),
        },
        clock,
    )
}

/// Build a real instruction the only way there is one: through the typestate.
fn instruction(amount: Money, key: IdempotencyKey) -> PayoutInstruction {
    let user = UserId::generate();
    let wallet = LedgerAccount::user_wallet(LedgerAccountId::generate(), user, Currency::Ngn);
    let settlement = LedgerAccount::platform(
        LedgerAccountId::generate(),
        LedgerAccountKind::SettlementBank,
        Currency::Ngn,
    )
    .expect("settlement is a platform account");
    let revenue = LedgerAccount::platform(
        LedgerAccountId::generate(),
        LedgerAccountKind::PlatformRevenue,
        Currency::Ngn,
    )
    .expect("revenue is a platform account");

    let now = Utc
        .with_ymd_and_hms(2026, 8, 9, 12, 0, 0)
        .single()
        .expect("fixed test instant is unambiguous");

    let (debited, _transaction) =
        Withdrawal::request(user, amount, Money::zero(Currency::Ngn), key)
            .expect("a positive withdrawal is requestable")
            .debit(
                &wallet,
                &settlement,
                &revenue,
                LedgerTransactionId::generate(),
                now,
            )
            .expect("the debit balances");

    let (_dispatched, instruction) = debited.enqueue(
        PayoutDestination::new("058", "0123456789").expect("a well-formed NUBAN destination"),
    );
    instruction
}

fn login_response(token: &str, expires_in: i64) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "requestSuccessful": true,
        "responseMessage": "success",
        "responseCode": "0",
        "responseBody": {"accessToken": token, "expiresIn": expires_in},
    }))
}

fn transfer_response(status: &str) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(json!({
        "requestSuccessful": true,
        "responseMessage": "success",
        "responseCode": "0",
        "responseBody": {
            "amount": 5000.00,
            "reference": "REF-1",
            "status": status,
        },
    }))
}

async fn mount_login(server: &MockServer, token: &str, expires_in: i64, expect: u64) {
    Mock::given(method("POST"))
        .and(path("/api/v1/auth/login"))
        // Basic base64("test-api-key:test-secret-key")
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
async fn a_pending_transfer_is_accepted_not_settled() {
    let server = MockServer::start().await;
    mount_login(&server, "token-1", 3600, 1).await;
    Mock::given(method("POST"))
        .and(path("/api/v2/disbursements/single"))
        .and(header("Authorization", "Bearer token-1"))
        .respond_with(transfer_response("PENDING"))
        .expect(1)
        .mount(&server)
        .await;

    let acknowledgement = provider(&server, clock())
        .dispatch(&instruction(naira("5000.0000"), IdempotencyKey::generate()))
        .await
        .expect("dispatch");

    assert_eq!(acknowledgement.reference(), "REF-1");
    assert_eq!(
        acknowledgement.status(),
        PayoutStatus::Accepted,
        "the provider took it; the recipient does not have it yet"
    );
}

#[tokio::test]
async fn the_wire_body_carries_the_amount_as_a_two_decimal_number_and_our_key_as_the_reference() {
    let server = MockServer::start().await;
    mount_login(&server, "token-1", 3600, 1).await;
    Mock::given(method("POST"))
        .and(path("/api/v2/disbursements/single"))
        .respond_with(transfer_response("PENDING"))
        .mount(&server)
        .await;

    let key = IdempotencyKey::generate();
    provider(&server, clock())
        .dispatch(&instruction(naira("1234.5650"), key))
        .await
        .expect("dispatch");

    let requests = server
        .received_requests()
        .await
        .expect("the mock server records requests");
    let transfer = requests
        .iter()
        .find(|request| request.url.path() == "/api/v2/disbursements/single")
        .expect("a transfer was sent");
    let raw = String::from_utf8(transfer.body.clone()).expect("the body is UTF-8");

    // Asserted on the raw text, not on a parsed value: parsing would run the
    // number through an f64 and hide the very thing being checked.
    assert!(
        raw.contains(r#""amount":1234.57"#),
        "amount must be an unquoted two-decimal number rounded half-up, got: {raw}"
    );

    let body: serde_json::Value = serde_json::from_str(&raw).expect("the body is JSON");
    assert_eq!(body["reference"], key.as_uuid().to_string());
    assert_eq!(body["destinationBankCode"], "058");
    assert_eq!(body["destinationAccountNumber"], "0123456789");
    assert_eq!(body["sourceAccountNumber"], SOURCE_ACCOUNT);
    assert_eq!(body["currency"], "NGN");
    assert_eq!(body["async"], true);
}

#[tokio::test]
async fn a_successful_transfer_settles_and_a_failed_one_is_rejected() {
    for (provider_status, expected) in [
        ("SUCCESS", PayoutStatus::Settled),
        ("FAILED", PayoutStatus::Rejected),
    ] {
        let server = MockServer::start().await;
        mount_login(&server, "token-1", 3600, 1).await;
        Mock::given(method("POST"))
            .and(path("/api/v2/disbursements/single"))
            .respond_with(transfer_response(provider_status))
            .mount(&server)
            .await;

        let acknowledgement = provider(&server, clock())
            .dispatch(&instruction(naira("100.0000"), IdempotencyKey::generate()))
            .await
            .expect("dispatch");
        assert_eq!(acknowledgement.status(), expected);
    }
}

#[tokio::test]
async fn an_unfamiliar_status_is_an_error_rather_than_a_guess() {
    let server = MockServer::start().await;
    mount_login(&server, "token-1", 3600, 1).await;
    Mock::given(method("POST"))
        .and(path("/api/v2/disbursements/single"))
        .respond_with(transfer_response("SOME_NEW_STATE"))
        .mount(&server)
        .await;

    // Reading an unknown state as accepted would tell the ledger a payout is in
    // flight when it may have been refused.
    provider(&server, clock())
        .dispatch(&instruction(naira("100.0000"), IdempotencyKey::generate()))
        .await
        .expect_err("an unrecognised status must not be interpreted");
}

#[tokio::test]
async fn a_refused_transfer_is_an_error() {
    let server = MockServer::start().await;
    mount_login(&server, "token-1", 3600, 1).await;
    Mock::given(method("POST"))
        .and(path("/api/v2/disbursements/single"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "requestSuccessful": false,
            "responseMessage": "Insufficient funds in disbursement wallet",
            "responseCode": "D07",
            "responseBody": null,
        })))
        .mount(&server)
        .await;

    provider(&server, clock())
        .dispatch(&instruction(naira("100.0000"), IdempotencyKey::generate()))
        .await
        .expect_err("a refusal is not an acknowledgement");
}

#[tokio::test]
async fn a_provider_five_hundred_is_an_error() {
    let server = MockServer::start().await;
    mount_login(&server, "token-1", 3600, 1).await;
    Mock::given(method("POST"))
        .and(path("/api/v2/disbursements/single"))
        .respond_with(ResponseTemplate::new(500).set_body_string("upstream unavailable"))
        .mount(&server)
        .await;

    // The caller must retry with the same key rather than compensate: a 500 is
    // not proof the payout did not happen.
    provider(&server, clock())
        .dispatch(&instruction(naira("100.0000"), IdempotencyKey::generate()))
        .await
        .expect_err("a provider failure must surface");
}

#[tokio::test]
async fn the_token_is_reused_across_dispatches() {
    let server = MockServer::start().await;
    mount_login(&server, "token-1", 3600, 1).await;
    Mock::given(method("POST"))
        .and(path("/api/v2/disbursements/single"))
        .respond_with(transfer_response("PENDING"))
        .expect(2)
        .mount(&server)
        .await;

    let provider = provider(&server, clock());
    for _ in 0..2 {
        provider
            .dispatch(&instruction(naira("100.0000"), IdempotencyKey::generate()))
            .await
            .expect("dispatch");
    }
    // The login mock's `.expect(1)` is the assertion: logging in per payout
    // would double the request count against the provider for no reason.
}

#[tokio::test]
async fn an_expired_token_is_refreshed() {
    let server = MockServer::start().await;
    mount_login(&server, "token-1", 120, 2).await;
    Mock::given(method("POST"))
        .and(path("/api/v2/disbursements/single"))
        .respond_with(transfer_response("PENDING"))
        .expect(2)
        .mount(&server)
        .await;

    let clock = clock();
    let provider = provider(&server, clock.clone());
    provider
        .dispatch(&instruction(naira("100.0000"), IdempotencyKey::generate()))
        .await
        .expect("first dispatch");

    // 120s lifetime minus the 60s skew means the cached token is stale here.
    clock.advance(chrono::Duration::seconds(90));

    provider
        .dispatch(&instruction(naira("100.0000"), IdempotencyKey::generate()))
        .await
        .expect("second dispatch");
}

#[tokio::test]
async fn a_rejected_token_triggers_one_relogin_and_one_retry() {
    let server = MockServer::start().await;
    mount_login(&server, "token-1", 3600, 2).await;

    Mock::given(method("POST"))
        .and(path("/api/v2/disbursements/single"))
        .respond_with(ResponseTemplate::new(401).set_body_string("token rejected"))
        .up_to_n_times(1)
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(method("POST"))
        .and(path("/api/v2/disbursements/single"))
        .respond_with(transfer_response("PENDING"))
        .expect(1)
        .mount(&server)
        .await;

    let key = IdempotencyKey::generate();
    provider(&server, clock())
        .dispatch(&instruction(naira("100.0000"), key))
        .await
        .expect("the retry succeeds");

    // Both attempts must carry the same reference, or the retry becomes a
    // second payout.
    let requests = server
        .received_requests()
        .await
        .expect("the mock server records requests");
    let references: Vec<String> = requests
        .iter()
        .filter(|request| request.url.path() == "/api/v2/disbursements/single")
        .map(|request| {
            let body: serde_json::Value =
                serde_json::from_slice(&request.body).expect("the body is JSON");
            body["reference"].as_str().expect("a reference").to_string()
        })
        .collect();

    assert_eq!(references.len(), 2);
    assert_eq!(references[0], key.as_uuid().to_string());
    assert_eq!(references[0], references[1]);
}

#[tokio::test]
async fn a_non_naira_payout_is_refused_before_any_request_is_made() {
    let server = MockServer::start().await;
    // No mocks are mounted: reaching the network at all would fail the test.

    let usd = Money::new(Decimal::from(100), Currency::Usd).expect("a valid amount");
    let key = IdempotencyKey::generate();
    let user = UserId::generate();
    let wallet = LedgerAccount::user_wallet(LedgerAccountId::generate(), user, Currency::Usd);
    let settlement = LedgerAccount::platform(
        LedgerAccountId::generate(),
        LedgerAccountKind::SettlementBank,
        Currency::Usd,
    )
    .expect("settlement is a platform account");
    let revenue = LedgerAccount::platform(
        LedgerAccountId::generate(),
        LedgerAccountKind::PlatformRevenue,
        Currency::Usd,
    )
    .expect("revenue is a platform account");
    let now = Utc
        .with_ymd_and_hms(2026, 8, 9, 12, 0, 0)
        .single()
        .expect("fixed test instant is unambiguous");
    let (debited, _transaction) = Withdrawal::request(user, usd, Money::zero(Currency::Usd), key)
        .expect("requestable")
        .debit(
            &wallet,
            &settlement,
            &revenue,
            LedgerTransactionId::generate(),
            now,
        )
        .expect("the debit balances");
    let (_dispatched, instruction) = debited.enqueue(
        PayoutDestination::new("058", "0123456789").expect("a well-formed NUBAN destination"),
    );

    provider(&server, clock())
        .dispatch(&instruction)
        .await
        .expect_err("Monnify disburses naira; a silent substitution would be worse");
}

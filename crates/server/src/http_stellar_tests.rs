//! The Stellar USDC endpoints, through the real router and the real wiring.
//!
//! `build_wallet` builds the rail from a `Config`, exactly as `main` does, so what is
//! tested is what ships: the route table, the extractors, the validation, the use
//! cases and Postgres. Only Horizon is a stand-in.

use std::sync::Arc;

use actix_web::{test, web, App};
use kudicall_common::UserId;
use kudicall_domain::identity::{AccessTokenVerifier, UserRole, VerifiedAccess};
use kudicall_domain::DomainError;
use serde_json::{json, Value};
use sqlx::PgPool;
use wiremock::MockServer;

use crate::config::Config;
use crate::wiring::stellar_tests::{
    config, deposit, insert_user, usd_balance, wallet, ISSUER, PLATFORM, SEED, SENDER,
};
use crate::wiring::WalletServices;

struct Verifier(UserId);

impl AccessTokenVerifier for Verifier {
    fn verify(&self, token: &str) -> Result<VerifiedAccess, DomainError> {
        (self.0.to_string() == token)
            .then_some(VerifiedAccess {
                user_id: self.0,
                role: UserRole::Buyer,
            })
            .ok_or(DomainError::InvalidAccessToken)
    }
}

/// Everything a test needs: a user, the wired services, and a Horizon stand-in.
struct Fixture {
    pool: PgPool,
    user: UserId,
    services: WalletServices,
    horizon: MockServer,
}

async fn fixture(pool: PgPool, extra: &[(&'static str, &'static str)]) -> Fixture {
    let horizon = MockServer::start().await;
    let cfg = config(&horizon.uri(), extra);
    let user = insert_user(&pool).await;
    let services = wallet(&cfg, pool.clone());
    Fixture {
        pool,
        user,
        services,
        horizon,
    }
}

/// A fixture whose rail may send: it has a signing key and a fee.
async fn sending(pool: PgPool) -> Fixture {
    fixture(
        pool,
        &[
            ("STELLAR_SIGNING_KEY", SEED),
            ("STELLAR_WITHDRAWAL_FEE_USD", "1.00"),
        ],
    )
    .await
}

/// Build the app the way `run` does: the same route table, and the Stellar pieces
/// registered only if the rail provides them.
macro_rules! app {
    ($f:expr) => {{
        let stellar_funding = $f
            .services
            .stellar
            .as_ref()
            .map(|s| s.start_stellar_funding.clone());
        let withdrawals_enabled = $f
            .services
            .stellar
            .as_ref()
            .is_some_and(|s| s.dispatch_stellar_payouts.is_some());
        let verifier: Arc<dyn AccessTokenVerifier> = Arc::new(Verifier($f.user));
        test::init_service(
            App::new()
                .app_data(web::Data::new(verifier))
                .app_data(web::Data::new($f.services.withdraw_funds.clone()))
                .configure(move |cfg: &mut web::ServiceConfig| {
                    if let Some(funding) = stellar_funding.clone() {
                        cfg.app_data(web::Data::new(funding));
                    }
                    if withdrawals_enabled {
                        cfg.app_data(web::Data::new(
                            kudicall_api::user::wallet::handlers::StellarWithdrawalsEnabled,
                        ));
                    }
                })
                .configure(super::configure),
        )
        .await
    }};
}

fn authed(f: &Fixture, uri: &str) -> test::TestRequest {
    test::TestRequest::post()
        .uri(uri)
        .insert_header(("Authorization", format!("Bearer {}", f.user)))
}

fn withdrawing(f: &Fixture, body: Value, key: &uuid::Uuid) -> test::TestRequest {
    authed(f, "/v1/wallet/withdraw/stellar")
        .insert_header(("Idempotency-Key", key.to_string()))
        .set_json(body)
}

/// A real, checksum-valid destination that is not the platform's own.
fn destination() -> &'static str {
    SENDER
}

/// `destination()` with one character changed: still the right shape, wrong checksum.
fn mistyped_destination() -> String {
    let mut chars: Vec<char> = SENDER.chars().collect();
    chars[10] = if chars[10] == 'A' { 'B' } else { 'A' };
    chars.into_iter().collect()
}

async fn error_field(resp: actix_web::dev::ServiceResponse) -> (u16, Value) {
    let status = resp.status().as_u16();
    (status, test::read_body_json(resp).await)
}

fn field_named(body: &Value, name: &str) -> bool {
    body.to_string().contains(&format!("\"{name}\""))
}

// ── POST /v1/wallet/fund/stellar ──────────────────────────────────────────

#[sqlx::test(migrations = "../../migrations")]
async fn a_deposit_is_opened_with_everything_needed_to_pay_it(pool: PgPool) {
    let f = fixture(pool, &[]).await;
    let app = app!(f);

    let resp = test::call_service(
        &app,
        authed(&f, "/v1/wallet/fund/stellar")
            .set_json(json!({ "amount": "50.00" }))
            .to_request(),
    )
    .await;

    assert_eq!(resp.status(), 202, "an intent is recorded, nothing is paid");
    let body: Value = test::read_body_json(resp).await;
    assert!(body["reference"].as_str().unwrap().starts_with("kc_"));
    assert_eq!(body["amount"], "50.00");
    assert_eq!(body["currency"], "USD");
    assert_eq!(body["platform_account"], PLATFORM);
    assert_eq!(body["asset_code"], "USDC");
    assert_eq!(body["asset_issuer"], ISSUER);
    assert_eq!(body["memo_type"], "id");
    chrono::DateTime::parse_from_rfc3339(body["expires_at"].as_str().unwrap())
        .expect("expires_at is an RFC 3339 timestamp");

    // The memo is a JSON *string*: it can be up to 2^63, which a JavaScript client
    // cannot hold in a number without silently changing the digits.
    let memo = body["memo"]
        .as_str()
        .expect("memo must be a string, not a number");
    assert!(memo.chars().all(|c| c.is_ascii_digit()), "{memo}");

    // And it is the memo the intent was actually stored under.
    let stored: Option<String> =
        sqlx::query_scalar("SELECT reference FROM funding_intents WHERE stellar_memo = $1::bigint")
            .bind(memo)
            .fetch_optional(&f.pool)
            .await
            .unwrap();
    assert_eq!(stored.as_deref(), body["reference"].as_str());
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_deposit_amount_that_is_not_a_positive_decimal_is_a_422_naming_the_field(pool: PgPool) {
    let f = fixture(pool, &[]).await;
    let app = app!(f);

    for amount in ["abc", "0", "-5", "", "1e3"] {
        let resp = test::call_service(
            &app,
            authed(&f, "/v1/wallet/fund/stellar")
                .set_json(json!({ "amount": amount }))
                .to_request(),
        )
        .await;
        let (status, body) = error_field(resp).await;
        assert_eq!(status, 422, "{amount:?}: {body}");
        assert!(field_named(&body, "amount"), "{amount:?}: {body}");
    }
    let intents: i64 = sqlx::query_scalar("SELECT count(*) FROM funding_intents")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(intents, 0, "a refused request leaves nothing behind");
}

#[sqlx::test(migrations = "../../migrations")]
async fn both_routes_require_a_login(pool: PgPool) {
    let f = sending(pool).await;
    let app = app!(f);

    for uri in ["/v1/wallet/fund/stellar", "/v1/wallet/withdraw/stellar"] {
        let anonymous = test::TestRequest::post()
            .uri(uri)
            .set_json(json!({ "amount": "5.00", "address": destination() }))
            .to_request();
        assert_eq!(
            test::call_service(&app, anonymous).await.status(),
            401,
            "{uri}"
        );

        let forged = test::TestRequest::post()
            .uri(uri)
            .insert_header(("Authorization", "Bearer not-a-token"))
            .set_json(json!({ "amount": "5.00", "address": destination() }))
            .to_request();
        assert_eq!(
            test::call_service(&app, forged).await.status(),
            401,
            "{uri}"
        );
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn with_the_rail_off_both_routes_are_a_clean_404(pool: PgPool) {
    let horizon = MockServer::start().await;
    let off = Config::build(crate::config::tests::getter(
        crate::config::tests::full_valid_map(),
    ))
    .unwrap();
    let user = insert_user(&pool).await;
    let f = Fixture {
        services: wallet(&off, pool.clone()),
        pool,
        user,
        horizon,
    };
    let app = app!(f);

    let fund = test::call_service(
        &app,
        authed(&f, "/v1/wallet/fund/stellar")
            .set_json(json!({ "amount": "50.00" }))
            .to_request(),
    )
    .await;
    assert_eq!(
        fund.status(),
        404,
        "not the framework's 500 for missing app data"
    );

    let withdraw = test::call_service(
        &app,
        withdrawing(
            &f,
            json!({ "amount": "5.00", "address": destination() }),
            &uuid::Uuid::new_v4(),
        )
        .to_request(),
    )
    .await;
    assert_eq!(withdraw.status(), 404);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_deposit_only_rail_takes_deposits_and_answers_withdrawals_with_404(pool: PgPool) {
    let f = fixture(pool, &[]).await; // no signing key
    let app = app!(f);

    let fund = test::call_service(
        &app,
        authed(&f, "/v1/wallet/fund/stellar")
            .set_json(json!({ "amount": "50.00" }))
            .to_request(),
    )
    .await;
    assert_eq!(fund.status(), 202);

    let withdraw = test::call_service(
        &app,
        withdrawing(
            &f,
            json!({ "amount": "5.00", "address": destination() }),
            &uuid::Uuid::new_v4(),
        )
        .to_request(),
    )
    .await;
    assert_eq!(withdraw.status(), 404);
}

// ── POST /v1/wallet/withdraw/stellar ──────────────────────────────────────

#[sqlx::test(migrations = "../../migrations")]
async fn a_withdrawal_reserves_amount_plus_fee_and_queues_one_stellar_payout(pool: PgPool) {
    let f = sending(pool).await;
    let stellar = f.services.stellar.as_ref().unwrap();
    deposit(
        &f.pool,
        &f.horizon,
        stellar,
        f.user,
        rust_decimal::dec!(100),
    )
    .await;
    let app = app!(f);

    let resp = test::call_service(
        &app,
        withdrawing(
            &f,
            json!({
                "amount": "30.00", "address": destination(),
                "memo_type": "id", "memo": "555"
            }),
            &uuid::Uuid::new_v4(),
        )
        .to_request(),
    )
    .await;

    assert_eq!(resp.status(), 202);
    let body: Value = test::read_body_json(resp).await;
    assert_eq!(body["amount"], "30.00");
    assert_eq!(
        body["fee"], "1.00",
        "the configured USD fee; the client cannot set it"
    );
    assert_eq!(body["total_debited"], "31.00");
    assert_eq!(body["available_balance"], "69.00");
    assert_eq!(body["currency"], "USD");

    // Reserved, not moved: the posted balance has not changed.
    assert_eq!(
        usd_balance(&f.pool, f.user).await,
        Some(rust_decimal::dec!(100))
    );

    let (kind, payload): (String, Value) = sqlx::query_as("SELECT kind, payload FROM outbox")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert_eq!(kind, "stellar_payout");
    // Read as JSON, not matched as text: Postgres renders JSONB with its own spacing.
    assert_eq!(payload["address"], destination());
    assert_eq!(payload["memo_type"], "id");
    assert_eq!(payload["memo"], "555", "the memo travels as a string");
    assert!(payload.get("bank_code").is_none(), "{payload}");
}

#[sqlx::test(migrations = "../../migrations")]
async fn retrying_with_the_same_key_returns_the_same_answer_and_reserves_nothing_twice(
    pool: PgPool,
) {
    let f = sending(pool).await;
    let stellar = f.services.stellar.as_ref().unwrap();
    deposit(
        &f.pool,
        &f.horizon,
        stellar,
        f.user,
        rust_decimal::dec!(100),
    )
    .await;
    let app = app!(f);
    let key = uuid::Uuid::new_v4();
    let request = || {
        withdrawing(
            &f,
            json!({ "amount": "30.00", "address": destination() }),
            &key,
        )
    };

    let first = test::call_service(&app, request().to_request()).await;
    let first_body: Value = test::read_body_json(first).await;
    let second = test::call_service(&app, request().to_request()).await;
    assert_eq!(second.status(), 202);
    let second_body: Value = test::read_body_json(second).await;

    assert_eq!(
        second_body, first_body,
        "a replay is byte-identical to the original"
    );
    let queued: i64 =
        sqlx::query_scalar("SELECT count(*) FROM outbox WHERE kind = 'stellar_payout'")
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(queued, 1, "no second payout");
}

#[sqlx::test(migrations = "../../migrations")]
async fn reusing_a_key_for_a_different_withdrawal_is_a_conflict(pool: PgPool) {
    let f = sending(pool).await;
    let stellar = f.services.stellar.as_ref().unwrap();
    deposit(
        &f.pool,
        &f.horizon,
        stellar,
        f.user,
        rust_decimal::dec!(100),
    )
    .await;
    let app = app!(f);
    let key = uuid::Uuid::new_v4();

    test::call_service(
        &app,
        withdrawing(
            &f,
            json!({ "amount": "30.00", "address": destination() }),
            &key,
        )
        .to_request(),
    )
    .await;
    // Same key, different amount.
    let conflict = test::call_service(
        &app,
        withdrawing(
            &f,
            json!({ "amount": "40.00", "address": destination() }),
            &key,
        )
        .to_request(),
    )
    .await;

    assert_eq!(conflict.status(), 409);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_withdrawal_needs_an_idempotency_key(pool: PgPool) {
    let f = sending(pool).await;
    let app = app!(f);

    let resp = test::call_service(
        &app,
        authed(&f, "/v1/wallet/withdraw/stellar")
            .set_json(json!({ "amount": "5.00", "address": destination() }))
            .to_request(),
    )
    .await;

    let (status, body) = error_field(resp).await;
    assert_eq!(status, 400);
    assert_eq!(body["code"], "request.idempotency_key");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_mistyped_address_is_refused_before_any_money_is_reserved(pool: PgPool) {
    let f = sending(pool).await;
    let stellar = f.services.stellar.as_ref().unwrap();
    deposit(
        &f.pool,
        &f.horizon,
        stellar,
        f.user,
        rust_decimal::dec!(100),
    )
    .await;
    let app = app!(f);

    let resp = test::call_service(
        &app,
        withdrawing(
            &f,
            json!({ "amount": "30.00", "address": mistyped_destination() }),
            &uuid::Uuid::new_v4(),
        )
        .to_request(),
    )
    .await;

    let (status, body) = error_field(resp).await;
    assert_eq!(status, 422);
    assert!(field_named(&body, "address"), "{body}");
    let queued: i64 =
        sqlx::query_scalar("SELECT count(*) FROM outbox WHERE kind = 'stellar_payout'")
            .fetch_one(&f.pool)
            .await
            .unwrap();
    assert_eq!(queued, 0, "nothing was reserved or queued");
}

#[sqlx::test(migrations = "../../migrations")]
async fn bad_memos_are_refused_with_the_field_that_is_wrong(pool: PgPool) {
    let f = sending(pool).await;
    let app = app!(f);

    for (body, field) in [
        // A memo with no type: most likely a client that forgot memo_type, and guessing
        // "none" would send money the recipient cannot attribute.
        (json!({ "memo": "123" }), "memo"),
        (json!({ "memo_type": "id" }), "memo"),
        (json!({ "memo_type": "id", "memo": "not-a-number" }), "memo"),
        (json!({ "memo_type": "id", "memo": "-1" }), "memo"),
        // One more than u64::MAX.
        (
            json!({ "memo_type": "id", "memo": "18446744073709551616" }),
            "memo",
        ),
        (
            json!({ "memo_type": "text", "memo": "x".repeat(29) }),
            "memo",
        ),
        (json!({ "memo_type": "text", "memo": "" }), "memo"),
        (json!({ "memo_type": "hash", "memo": "ab" }), "memo_type"),
        (json!({ "memo_type": "return", "memo": "ab" }), "memo_type"),
    ] {
        let mut request = json!({ "amount": "5.00", "address": destination() });
        request
            .as_object_mut()
            .unwrap()
            .extend(body.as_object().unwrap().clone());

        let resp = test::call_service(
            &app,
            withdrawing(&f, request.clone(), &uuid::Uuid::new_v4()).to_request(),
        )
        .await;

        let (status, answer) = error_field(resp).await;
        assert_eq!(status, 422, "{request}: {answer}");
        assert!(field_named(&answer, field), "{request}: {answer}");
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_largest_possible_memo_is_accepted_and_survives_intact(pool: PgPool) {
    let f = sending(pool).await;
    let stellar = f.services.stellar.as_ref().unwrap();
    deposit(
        &f.pool,
        &f.horizon,
        stellar,
        f.user,
        rust_decimal::dec!(100),
    )
    .await;
    let app = app!(f);

    let resp = test::call_service(
        &app,
        withdrawing(
            &f,
            json!({
                "amount": "5.00", "address": destination(),
                "memo_type": "id", "memo": "18446744073709551615"
            }),
            &uuid::Uuid::new_v4(),
        )
        .to_request(),
    )
    .await;

    assert_eq!(resp.status(), 202);
    let payload: String = sqlx::query_scalar("SELECT payload::text FROM outbox")
        .fetch_one(&f.pool)
        .await
        .unwrap();
    assert!(
        payload.contains("18446744073709551615"),
        "u64::MAX must not be rounded: {payload}"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_withdrawal_to_the_platforms_own_account_is_refused_with_a_message_about_that(
    pool: PgPool,
) {
    let f = sending(pool).await;
    let stellar = f.services.stellar.as_ref().unwrap();
    deposit(
        &f.pool,
        &f.horizon,
        stellar,
        f.user,
        rust_decimal::dec!(100),
    )
    .await;
    let app = app!(f);

    let resp = test::call_service(
        &app,
        withdrawing(
            &f,
            json!({ "amount": "5.00", "address": PLATFORM }),
            &uuid::Uuid::new_v4(),
        )
        .to_request(),
    )
    .await;

    let (status, body) = error_field(resp).await;
    assert_eq!(status, 422);
    assert!(field_named(&body, "address"), "{body}");
    assert!(
        body.to_string().contains("platform"),
        "not the bank-account message the shared mapping would give: {body}"
    );
    assert!(!body.to_string().contains("NUBAN"), "{body}");
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_fee_counts_toward_what_the_user_must_hold(pool: PgPool) {
    let f = sending(pool).await;
    let stellar = f.services.stellar.as_ref().unwrap();
    deposit(
        &f.pool,
        &f.horizon,
        stellar,
        f.user,
        rust_decimal::dec!(100),
    )
    .await;
    let app = app!(f);

    // $100 is held, so $100 cannot be withdrawn: it needs $101 with the $1 fee.
    let resp = test::call_service(
        &app,
        withdrawing(
            &f,
            json!({ "amount": "100.00", "address": destination() }),
            &uuid::Uuid::new_v4(),
        )
        .to_request(),
    )
    .await;

    let (status, _) = error_field(resp).await;
    assert_eq!(status, 422);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_user_with_no_usd_wallet_gets_a_404(pool: PgPool) {
    let f = sending(pool).await; // never deposited, so no wallet
    let app = app!(f);

    let resp = test::call_service(
        &app,
        withdrawing(
            &f,
            json!({ "amount": "5.00", "address": destination() }),
            &uuid::Uuid::new_v4(),
        )
        .to_request(),
    )
    .await;

    assert_eq!(resp.status(), 404);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_client_cannot_name_the_fee_or_the_payer(pool: PgPool) {
    // Extra body fields are not an input: the fee is configuration and the payer is the
    // token. Unknown fields must not change the outcome (mass assignment).
    let f = sending(pool).await;
    let stellar = f.services.stellar.as_ref().unwrap();
    deposit(
        &f.pool,
        &f.horizon,
        stellar,
        f.user,
        rust_decimal::dec!(100),
    )
    .await;
    let app = app!(f);

    let resp = test::call_service(
        &app,
        withdrawing(
            &f,
            json!({
                "amount": "30.00", "address": destination(),
                "fee": "0.00", "user_id": UserId::generate().to_string()
            }),
            &uuid::Uuid::new_v4(),
        )
        .to_request(),
    )
    .await;

    assert_eq!(resp.status(), 202);
    let body: Value = test::read_body_json(resp).await;
    assert_eq!(body["fee"], "1.00", "the client's `fee` was ignored");
    assert_eq!(
        usd_balance(&f.pool, f.user).await,
        Some(rust_decimal::dec!(100))
    );
}

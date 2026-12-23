//! Transaction PIN through production routing, real Argon2 and real SQL.

use std::sync::{Arc, Mutex};

use actix_web::{http::StatusCode, test, web, App};
use async_trait::async_trait;
use kudicall_app::identity::pin::{RequestPinReset, ResetPin, SetPin, VerifyPin, VerifyPinReset};
use kudicall_app::identity::policy::{OtpPolicy, PinPolicy};
use kudicall_common::{SecretString, SystemClock, UserId};
use kudicall_domain::identity::{
    AccessTokenVerifier, OtpCode, OtpSender, PhoneNumber, UserRole, VerifiedAccess,
};
use kudicall_domain::DomainError;
use kudicall_infra::crypto::{Argon2PinHasher, HmacOtpHasher};
use kudicall_infra::postgres::identity::{
    PgOtpChallengeRepository, PgPinUnitOfWork, PgUserRepository,
};
use serde_json::{json, Value};
use sqlx::PgPool;

struct Verifier(UserId);
impl AccessTokenVerifier for Verifier {
    fn verify(&self, token: &str) -> Result<VerifiedAccess, DomainError> {
        (token == self.0.to_string())
            .then_some(VerifiedAccess {
                user_id: self.0,
                role: UserRole::Buyer,
            })
            .ok_or(DomainError::InvalidAccessToken)
    }
}

/// Records the code instead of sending an SMS.
struct RecordingSender(Arc<Mutex<Vec<(String, String)>>>);
#[async_trait]
impl OtpSender for RecordingSender {
    async fn send(&self, phone: &PhoneNumber, code: &OtpCode) -> Result<(), DomainError> {
        self.0
            .lock()
            .unwrap()
            .push((phone.as_str().to_string(), code.as_str().to_string()));
        Ok(())
    }
}

const PHONE: &str = "+2348070001001";

struct Fixture {
    user: UserId,
    verifier: Arc<dyn AccessTokenVerifier>,
    sms: Arc<Mutex<Vec<(String, String)>>>,
    set_pin: Arc<SetPin>,
    verify_pin: Arc<VerifyPin>,
    request_reset: Arc<RequestPinReset>,
    verify_reset: Arc<VerifyPinReset>,
    reset_pin: Arc<ResetPin>,
}

impl Fixture {
    async fn new(pool: &PgPool) -> Self {
        let user = UserId::generate();
        sqlx::query("INSERT INTO users (id, phone_number) VALUES ($1, $2)")
            .bind(user.as_uuid())
            .bind(PHONE)
            .execute(pool)
            .await
            .unwrap();
        let secret = SecretString::new("a-sufficiently-long-jwt-secret-1234");
        let clock = Arc::new(SystemClock);
        let uow = Arc::new(PgPinUnitOfWork::new(pool.clone()));
        let hasher = Arc::new(Argon2PinHasher::new());
        let otp_hasher = Arc::new(HmacOtpHasher::from_jwt_secret(&secret));
        let users = Arc::new(PgUserRepository::new(pool.clone()));
        let sms = Arc::new(Mutex::new(Vec::new()));
        Self {
            user,
            verifier: Arc::new(Verifier(user)),
            sms: sms.clone(),
            set_pin: Arc::new(SetPin::new(uow.clone(), hasher.clone())),
            verify_pin: Arc::new(VerifyPin::new(
                uow.clone(),
                hasher.clone(),
                clock.clone(),
                PinPolicy::default(),
            )),
            request_reset: Arc::new(RequestPinReset::new(
                users.clone(),
                uow.clone(),
                Arc::new(PgOtpChallengeRepository::new(pool.clone())),
                Arc::new(RecordingSender(sms)),
                otp_hasher.clone(),
                clock.clone(),
                OtpPolicy::default(),
            )),
            verify_reset: Arc::new(VerifyPinReset::new(
                users,
                uow.clone(),
                otp_hasher,
                clock.clone(),
                PinPolicy::default(),
            )),
            reset_pin: Arc::new(ResetPin::new(uow, hasher, clock)),
        }
    }
}

macro_rules! app {
    ($f:expr) => {
        test::init_service(
            App::new()
                .app_data(web::Data::new($f.verifier.clone()))
                .app_data(web::Data::new($f.set_pin.clone()))
                .app_data(web::Data::new($f.verify_pin.clone()))
                .app_data(web::Data::new($f.request_reset.clone()))
                .app_data(web::Data::new($f.verify_reset.clone()))
                .app_data(web::Data::new($f.reset_pin.clone()))
                .configure(super::configure),
        )
        .await
    };
}

fn post(actor: Option<UserId>, uri: &str, body: Value) -> test::TestRequest {
    let req = test::TestRequest::post().uri(uri).set_json(body);
    match actor {
        Some(id) => req.insert_header(("Authorization", format!("Bearer {id}"))),
        None => req,
    }
}

macro_rules! call {
    ($app:expr, $req:expr $(,)?) => {{
        let response = test::call_service(&$app, $req.to_request()).await;
        let status = response.status();
        let body = test::read_body(response).await;
        (
            status,
            serde_json::from_slice::<Value>(&body).unwrap_or(Value::Null),
        )
    }};
}

#[sqlx::test(migrations = "../../migrations")]
async fn set_verify_and_lockout_over_http(pool: PgPool) {
    let f = Fixture::new(&pool).await;
    let app = app!(f);
    let u = Some(f.user);

    let (status, body) = call!(app, post(u, "/v1/user/pin", json!({"pin": "483920"})));
    assert_eq!(
        (status, body["success"].clone()),
        (StatusCode::OK, json!(true))
    );

    // a second set must not overwrite the PIN
    let (status, body) = call!(app, post(u, "/v1/user/pin", json!({"pin": "111111"})));
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(body["code"], "pin.already_set");

    let (status, _) = call!(
        app,
        post(u, "/v1/user/pin/verify", json!({"pin": "483920"}))
    );
    assert_eq!(status, StatusCode::OK);

    // four wrong tries are 403 (never 401), the fifth trips the lock
    for _ in 0..4 {
        let (status, body) = call!(
            app,
            post(u, "/v1/user/pin/verify", json!({"pin": "000000"}))
        );
        assert_eq!(status, StatusCode::FORBIDDEN);
        assert_eq!(body["code"], "pin.incorrect");
        assert!(!body.to_string().contains("000000"));
    }
    let (status, body) = call!(
        app,
        post(u, "/v1/user/pin/verify", json!({"pin": "000000"}))
    );
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(body["code"], "pin.locked");

    // regression: the counter must have been committed, or even the right PIN
    // would be accepted after five failures
    let (status, body) = call!(
        app,
        post(u, "/v1/user/pin/verify", json!({"pin": "483920"}))
    );
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(body["code"], "pin.locked");
}

#[sqlx::test(migrations = "../../migrations")]
async fn otp_gated_reset_replaces_the_pin_exactly_once(pool: PgPool) {
    let f = Fixture::new(&pool).await;
    let app = app!(f);
    let u = Some(f.user);
    call!(app, post(u, "/v1/user/pin", json!({"pin": "483920"})));

    // no verified code yet
    let (status, body) = call!(app, post(u, "/v1/user/pin/reset", json!({"pin": "719305"})));
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["code"], "pin.reset_not_authorized");

    let (status, issued) = call!(app, post(u, "/v1/user/pin/reset/request", json!({})));
    assert_eq!(status, StatusCode::OK);
    let challenge = issued["challenge_id"].as_str().unwrap().to_string();
    // the code went to the account's own phone
    let (sent_to, code) = f.sms.lock().unwrap()[0].clone();
    assert_eq!(sent_to, PHONE);

    let (status, _) = call!(
        app,
        post(
            u,
            "/v1/user/pin/reset/verify",
            json!({"challenge_id": challenge, "code": "000000"}),
        ),
    );
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    let (status, _) = call!(
        app,
        post(
            u,
            "/v1/user/pin/reset/verify",
            json!({"challenge_id": challenge, "code": code}),
        ),
    );
    assert_eq!(status, StatusCode::OK);

    let (status, _) = call!(app, post(u, "/v1/user/pin/reset", json!({"pin": "719305"})));
    assert_eq!(status, StatusCode::OK);

    let (old, _) = call!(
        app,
        post(u, "/v1/user/pin/verify", json!({"pin": "483920"}))
    );
    let (new, _) = call!(
        app,
        post(u, "/v1/user/pin/verify", json!({"pin": "719305"}))
    );
    assert_eq!((old, new), (StatusCode::FORBIDDEN, StatusCode::OK));

    // the window was consumed: a second change needs a new code
    let (status, body) = call!(app, post(u, "/v1/user/pin/reset", json!({"pin": "222222"})));
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(body["code"], "pin.reset_not_authorized");
}

#[sqlx::test(migrations = "../../migrations")]
async fn every_pin_route_requires_a_bearer_token(pool: PgPool) {
    let f = Fixture::new(&pool).await;
    let app = app!(f);
    for uri in [
        "/v1/user/pin",
        "/v1/user/pin/verify",
        "/v1/user/pin/reset/request",
        "/v1/user/pin/reset/verify",
        "/v1/user/pin/reset",
    ] {
        let (status, _) = call!(app, post(None, uri, json!({"pin": "483920"})));
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri}");
    }
}

/// A PIN stored in `users.transaction_pin_hash` by an earlier code path (here a
/// four-digit one, allowed under the legacy 4-6 rule) verifies over HTTP.
#[sqlx::test(migrations = "../../migrations")]
async fn a_four_digit_pin_already_in_the_column_still_verifies(pool: PgPool) {
    use kudicall_domain::identity::{PinHasher, TransactionPin};
    let f = Fixture::new(&pool).await;
    let stored = Argon2PinHasher::new().hash(&TransactionPin::parse_candidate("4321").unwrap());
    sqlx::query("UPDATE users SET transaction_pin_hash = $2 WHERE id = $1")
        .bind(f.user.as_uuid())
        .bind(stored.as_str())
        .execute(&pool)
        .await
        .unwrap();
    let app = app!(f);
    let (status, _) = call!(
        app,
        post(Some(f.user), "/v1/user/pin/verify", json!({"pin": "4321"}))
    );
    assert_eq!(status, StatusCode::OK);
}

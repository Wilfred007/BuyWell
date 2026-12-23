//! Registered fallback through the real HTTP router and persistence adapters.
use actix_web::{test, web, App};
use kudicall_app::calls::trigger_pstn_fallback::TriggerPstnFallback;
use kudicall_common::{CallId, Clock, SystemClock, UserId};
use kudicall_domain::calls::port::{CallRepository, SfuProvider};
use kudicall_domain::calls::{Call, CallType, DispatchKind};
use kudicall_domain::identity::{AccessTokenVerifier, UserRole, VerifiedAccess};
use kudicall_domain::DomainError;
use kudicall_infra::postgres::{calls::PgCallRepository, identity::PgUserRepository};
use kudicall_infra::redis::calls::RedisPstnDispatchGuard;
use sqlx::PgPool;
use std::sync::{Arc, Mutex};

struct Verifier(UserId);
impl AccessTokenVerifier for Verifier {
    fn verify(&self, token: &str) -> Result<VerifiedAccess, DomainError> {
        if token == self.0.to_string() {
            Ok(VerifiedAccess {
                user_id: self.0,
                role: UserRole::Buyer,
            })
        } else {
            Err(DomainError::InvalidAccessToken)
        }
    }
}

#[derive(Default)]
struct DialRecorder(Mutex<Vec<String>>);
#[async_trait::async_trait]
impl SfuProvider for DialRecorder {
    async fn mint_room_token(&self, _: &str, _: &str) -> Result<String, DomainError> {
        panic!("unexpected token request")
    }
    fn server_url(&self) -> String {
        panic!("unexpected URL request")
    }
    async fn end_room(&self, _: &str) -> Result<(), DomainError> {
        panic!("unexpected room deletion")
    }
    async fn dial_out_pstn(&self, room: &str, phone: &str, _: &str) -> Result<String, DomainError> {
        self.0.lock().unwrap().push(phone.into());
        Ok(room.into())
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn registered_fallback_http_authorizes_actor_and_deduplicates(pool: PgPool) {
    let caller = UserId::generate();
    let callee = UserId::generate();
    let stranger = UserId::generate();
    for (id, phone) in [
        (caller, "+2348070001001"),
        (callee, "+2348070001002"),
        (stranger, "+2348070001003"),
    ] {
        sqlx::query("INSERT INTO users (id, phone_number, phone_verified) VALUES ($1,$2,true)")
            .bind(id.as_uuid())
            .bind(phone)
            .execute(&pool)
            .await
            .unwrap();
    }
    let clock = Arc::new(SystemClock);
    let calls = Arc::new(PgCallRepository::new(pool.clone()));
    let row = Call::new(
        CallId::generate(),
        caller,
        DispatchKind::Direct {
            callee_user_id: callee,
        },
        CallType::Audio,
        uuid::Uuid::new_v4().to_string(),
        clock.now(),
    );
    calls.create(&row).await.unwrap();
    let guard = Arc::new(
        RedisPstnDispatchGuard::connect(
            &std::env::var("REDIS_URL").expect("REDIS_URL required"),
            &format!("test:g2:{}", uuid::Uuid::new_v4()),
            vec!["sim-1".into()],
            std::time::Duration::from_secs(300),
            std::time::Duration::from_secs(120),
            10,
        )
        .await
        .unwrap(),
    );
    let recorder = Arc::new(DialRecorder::default());
    let uc = Arc::new(TriggerPstnFallback::new(
        calls,
        Arc::new(PgUserRepository::new(pool)),
        guard,
        recorder.clone(),
        clock,
    ));
    for (actor, dispatched) in [
        (stranger, None),
        (caller, Some(true)),
        (caller, Some(false)),
    ] {
        let verifier: Arc<dyn AccessTokenVerifier> = Arc::new(Verifier(actor));
        let app = test::init_service(
            App::new()
                .app_data(web::Data::new(verifier))
                .app_data(web::Data::new(uc.clone()))
                .configure(super::configure),
        )
        .await;
        let req = test::TestRequest::post()
            .uri(&format!("/v1/calls/{}/pstn-fallback", row.channel_id))
            .insert_header(("Authorization", format!("Bearer {actor}")))
            .set_json(serde_json::json!({"callee_user_id": callee}))
            .to_request();
        let response = test::call_service(&app, req).await;
        if actor == stranger {
            assert_eq!(response.status(), 403);
            assert!(recorder.0.lock().unwrap().is_empty());
        } else {
            assert_eq!(response.status(), 200);
            let body: serde_json::Value = test::read_body_json(response).await;
            assert_eq!(body["dispatched"], serde_json::json!(dispatched.unwrap()));
        }
    }
    assert_eq!(
        *recorder.0.lock().unwrap(),
        vec!["+2348070001002".to_string()]
    );
}

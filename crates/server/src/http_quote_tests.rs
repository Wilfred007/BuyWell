//! Service quotes through production commerce composition, routing and SQL.

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

use actix_web::{test, web, App};
use kudicall_common::{ServiceId, UserId};
use kudicall_domain::identity::{AccessTokenVerifier, UserRole, VerifiedAccess};
use kudicall_domain::realtime::{RealtimeEvent, RealtimePublisher};
use kudicall_domain::DomainError;
use rust_decimal::dec;
use serde_json::{json, Value};
use sqlx::PgPool;

struct Verifier(Vec<(UserId, UserRole)>);
impl AccessTokenVerifier for Verifier {
    fn verify(&self, token: &str) -> Result<VerifiedAccess, DomainError> {
        self.0
            .iter()
            .find(|(id, _)| id.to_string() == token)
            .map(|(id, role)| VerifiedAccess {
                user_id: *id,
                role: *role,
            })
            .ok_or(DomainError::InvalidAccessToken)
    }
}

#[derive(Default)]
struct Events {
    received: Mutex<Vec<(UserId, RealtimeEvent)>>,
    fail: AtomicBool,
}
#[async_trait::async_trait]
impl RealtimePublisher for Events {
    async fn publish(&self, user: UserId, event: RealtimeEvent) -> Result<(), DomainError> {
        if self.fail.load(Ordering::SeqCst) {
            return Err(DomainError::Storage("test transport unavailable".into()));
        }
        self.received.lock().unwrap().push((user, event));
        Ok(())
    }
}

struct Fixture {
    owner: UserId,
    manager: UserId,
    staff: UserId,
    outsider: UserId,
    customer: UserId,
    service: ServiceId,
    verifier: Arc<dyn AccessTokenVerifier>,
    commerce: crate::wiring::CommerceServices,
    events: Arc<Events>,
}

impl Fixture {
    async fn new(pool: &PgPool) -> Self {
        let [owner, manager, staff, outsider, customer] =
            std::array::from_fn(|_| UserId::generate());
        let roles = vec![
            (owner, UserRole::Seller),
            (manager, UserRole::Seller),
            (staff, UserRole::Seller),
            (outsider, UserRole::Seller),
            (customer, UserRole::Buyer),
        ];
        for (index, (id, role)) in roles.iter().enumerate() {
            sqlx::query("INSERT INTO users (id, phone_number, role) VALUES ($1,$2,$3)")
                .bind(id.as_uuid())
                .bind(format!("+23480700010{index:02}"))
                .bind(role.as_str())
                .execute(pool)
                .await
                .unwrap();
        }
        let store = uuid::Uuid::new_v4();
        let category = uuid::Uuid::new_v4();
        let service = ServiceId::generate();
        sqlx::query("INSERT INTO stores (id, owner_user_id, name, store_type) VALUES ($1,$2,'Salon','service')")
            .bind(store).bind(owner.as_uuid()).execute(pool).await.unwrap();
        for (id, role) in [(owner, "owner"), (manager, "manager"), (staff, "staff")] {
            sqlx::query(
                "INSERT INTO store_team_members (store_id, user_id, role) VALUES ($1,$2,$3)",
            )
            .bind(store)
            .bind(id.as_uuid())
            .bind(role)
            .execute(pool)
            .await
            .unwrap();
        }
        sqlx::query("INSERT INTO catalog_categories (id, name) VALUES ($1,'Beauty')")
            .bind(category)
            .execute(pool)
            .await
            .unwrap();
        sqlx::query!(
            "INSERT INTO services (id, store_id, category_id, name, price_amount) VALUES ($1,$2,$3,'Bridal styling',20000.00)",
            service.as_uuid(), store, category,
        ).execute(pool).await.unwrap();
        let events = Arc::new(Events::default());
        let promotion = crate::wiring::build_promotion(pool.clone());
        let commerce = crate::wiring::build_commerce(
            pool.clone(),
            dec!(0.01),
            events.clone(),
            promotion.record_activity,
        );
        Self {
            owner,
            manager,
            staff,
            outsider,
            customer,
            service,
            verifier: Arc::new(Verifier(roles)),
            commerce,
            events,
        }
    }
}

fn submit(actor: UserId, service: ServiceId, body: Value) -> test::TestRequest {
    test::TestRequest::post()
        .uri(&format!("/v1/services/{service}/quotes"))
        .insert_header(("Authorization", format!("Bearer {actor}")))
        .set_json(body)
}

fn list(actor: UserId) -> test::TestRequest {
    test::TestRequest::get()
        .uri("/v1/service-quotes")
        .insert_header(("Authorization", format!("Bearer {actor}")))
}

#[sqlx::test(migrations = "../../migrations")]
async fn quote_http_persists_replaces_notifies_and_scopes_reads(pool: PgPool) {
    let f = Fixture::new(&pool).await;
    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(f.verifier.clone()))
            .app_data(web::Data::new(f.commerce.submit_quote.clone()))
            .app_data(web::Data::new(f.commerce.list_my_quotes.clone()))
            .configure(super::configure),
    )
    .await;
    let req = submit(
        f.owner,
        f.service,
        json!({"customer_user_id": f.customer, "quoted_price": "25000.1234"}),
    );
    let response = test::call_service(&app, req.to_request()).await;
    assert_eq!(response.status(), 200);
    let first: Value = test::read_body_json(response).await;
    assert_eq!(first["quoted_price"], "25000.1234");
    assert_eq!(first["currency"], "NGN");
    assert_eq!(first["vendor_user_id"], f.owner.to_string());
    assert_eq!(first["service_id"], f.service.to_string());
    let created =
        chrono::DateTime::parse_from_rfc3339(first["created_at"].as_str().unwrap()).unwrap();
    let expires =
        chrono::DateTime::parse_from_rfc3339(first["expires_at"].as_str().unwrap()).unwrap();
    assert_eq!(expires - created, chrono::Duration::hours(24));
    let notice: String = sqlx::query_scalar("SELECT body FROM messages")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(notice, "Price updated to ₦25000.1234 for Bridal styling");
    {
        let received = f.events.received.lock().unwrap();
        assert_eq!(received.len(), 1);
        assert_eq!(received[0].0, f.customer);
        match &received[0].1 {
            RealtimeEvent::QuoteReceived {
                quote_id,
                service_id,
                store_id,
                quoted_price,
            } => {
                assert_eq!(quote_id.to_string(), first["id"]);
                assert_eq!(*service_id, f.service);
                assert_eq!(store_id.to_string(), first["store_id"]);
                assert_eq!(quoted_price.amount(), dec!(25000.1234));
            }
            event => panic!("unexpected event: {event:?}"),
        }
    }
    // Force expiry to prove the HTTP read boundary and renewal semantics.
    sqlx::query("UPDATE service_quotes SET expires_at = now() - interval '1 second'")
        .execute(&pool)
        .await
        .unwrap();
    let expired: Value = test::call_and_read_body_json(&app, list(f.customer).to_request()).await;
    assert_eq!(expired["quotes"], json!([]));
    let req = submit(
        f.manager,
        f.service,
        json!({"customer_user_id": f.customer, "quoted_price": "30000.10"}),
    );
    let response = test::call_service(&app, req.to_request()).await;
    assert_eq!(response.status(), 200);
    let second: Value = test::read_body_json(response).await;
    assert_eq!(second["id"], first["id"]);
    assert_eq!(second["created_at"], first["created_at"]);
    assert_eq!(second["vendor_user_id"], f.manager.to_string());
    assert_eq!(second["quoted_price"], "30000.10");
    assert!(second["updated_at"].as_str() >= first["updated_at"].as_str());
    let own: Value = test::call_and_read_body_json(&app, list(f.customer).to_request()).await;
    assert_eq!(own["quotes"], json!([second]));
    // Query-string identities cannot redirect the caller's scope.
    let req = list(f.outsider).uri(&format!(
        "/v1/service-quotes?customer_user_id={}",
        f.customer
    ));
    let other: Value = test::call_and_read_body_json(&app, req.to_request()).await;
    assert_eq!(other["quotes"], json!([]));
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM service_quotes")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM messages")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 2);
    assert_eq!(f.events.received.lock().unwrap().len(), 2);
}

#[sqlx::test(migrations = "../../migrations")]
async fn quote_http_rejects_auth_ownership_identity_and_invalid_prices_without_writes(
    pool: PgPool,
) {
    let f = Fixture::new(&pool).await;
    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(f.verifier.clone()))
            .app_data(web::Data::new(f.commerce.submit_quote.clone()))
            .app_data(web::Data::new(f.commerce.list_my_quotes.clone()))
            .configure(super::configure),
    )
    .await;
    let valid = json!({"customer_user_id": f.customer, "quoted_price": "25000.00"});
    for token in [None, Some("invalid")] {
        for (method, uri) in [
            (
                actix_web::http::Method::POST,
                format!("/v1/services/{}/quotes", f.service),
            ),
            (actix_web::http::Method::GET, "/v1/service-quotes".into()),
        ] {
            let mut req = test::TestRequest::default()
                .method(method)
                .uri(&uri)
                .set_json(&valid);
            if let Some(token) = token {
                req = req.insert_header(("Authorization", format!("Bearer {token}")));
            }
            assert_eq!(
                test::call_service(&app, req.to_request()).await.status(),
                401
            );
        }
    }
    for actor in [f.staff, f.outsider, f.customer] {
        assert_eq!(
            test::call_service(&app, submit(actor, f.service, valid.clone()).to_request())
                .await
                .status(),
            403
        );
    }
    assert_eq!(
        test::call_service(
            &app,
            submit(f.owner, ServiceId::generate(), valid.clone()).to_request()
        )
        .await
        .status(),
        404
    );
    for (body, status) in [
        (
            json!({"customer_user_id": UserId::generate(), "quoted_price": "25.00"}),
            404,
        ),
        (
            json!({"customer_user_id": f.owner, "quoted_price": "25.00"}),
            422,
        ),
        (
            json!({"customer_user_id": "bad-id", "quoted_price": "25.00"}),
            400,
        ),
        (
            json!({"customer_user_id": f.customer, "quoted_price": 25}),
            400,
        ),
        (
            json!({"customer_user_id": f.customer, "quoted_price": "25", "actor_user_id": f.owner}),
            400,
        ),
        (
            json!({"customer_user_id": f.customer, "quoted_price": "25", "store_id": uuid::Uuid::new_v4()}),
            400,
        ),
    ] {
        assert_eq!(
            test::call_service(&app, submit(f.owner, f.service, body).to_request())
                .await
                .status(),
            status
        );
    }
    for price in [
        "",
        "0",
        "-1",
        "1.00001",
        "not-money",
        "10000000000000000",
        "99999999999999999999999999999.99",
    ] {
        let req = submit(
            f.owner,
            f.service,
            json!({"customer_user_id": f.customer, "quoted_price": price}),
        );
        assert_eq!(
            test::call_service(&app, req.to_request()).await.status(),
            422,
            "{price}"
        );
    }
    for table in ["service_quotes", "conversations", "messages"] {
        let count: i64 = sqlx::query_scalar(&format!("SELECT count(*) FROM {table}"))
            .fetch_one(&pool)
            .await
            .unwrap();
        assert_eq!(count, 0, "rejection wrote to {table}");
    }
    assert!(f.events.received.lock().unwrap().is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn quote_http_documents_chat_partial_failure_and_best_effort_realtime(pool: PgPool) {
    let f = Fixture::new(&pool).await;
    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(f.verifier.clone()))
            .app_data(web::Data::new(f.commerce.submit_quote.clone()))
            .app_data(web::Data::new(f.commerce.list_my_quotes.clone()))
            .configure(super::configure),
    )
    .await;
    // A controlled database constraint forces the chat adapter to fail.
    sqlx::query("ALTER TABLE messages ADD CONSTRAINT reject_test_notices CHECK (body = '')")
        .execute(&pool)
        .await
        .unwrap();
    let body = json!({"customer_user_id": f.customer, "quoted_price": "25.1234"});
    let response =
        test::call_service(&app, submit(f.owner, f.service, body.clone()).to_request()).await;
    assert_eq!(response.status(), 500);
    let saved: Value = test::call_and_read_body_json(&app, list(f.customer).to_request()).await;
    assert_eq!(saved["quotes"].as_array().unwrap().len(), 1);
    assert_eq!(saved["quotes"][0]["quoted_price"], "25.1234");
    assert!(f.events.received.lock().unwrap().is_empty());
    sqlx::query("ALTER TABLE messages DROP CONSTRAINT reject_test_notices")
        .execute(&pool)
        .await
        .unwrap();
    f.events.fail.store(true, Ordering::SeqCst);
    let response = test::call_service(&app, submit(f.owner, f.service, body).to_request()).await;
    assert_eq!(response.status(), 200);
    let retried: Value = test::read_body_json(response).await;
    assert_eq!(retried["id"], saved["quotes"][0]["id"]);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM messages")
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
}

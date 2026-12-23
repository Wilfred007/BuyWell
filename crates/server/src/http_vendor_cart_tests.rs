//! Real HTTP proof for canonical cart sync, audience and customer quote dismissal.

use actix_web::{test, web, App};
use kudicall_common::{ProductId, StoreId, UserId};
use kudicall_domain::{
    identity::{AccessTokenVerifier, UserRole, VerifiedAccess},
    realtime::{RealtimeEvent, RealtimePublisher},
    DomainError,
};
use rust_decimal::dec;
use serde_json::{json, Value};
use sqlx::PgPool;
use std::sync::{Arc, Mutex};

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
struct Events(Mutex<Vec<(UserId, RealtimeEvent)>>);
#[async_trait::async_trait]
impl RealtimePublisher for Events {
    async fn publish(&self, user: UserId, event: RealtimeEvent) -> Result<(), DomainError> {
        self.0.lock().unwrap().push((user, event));
        Ok(())
    }
}
struct Fixture {
    owner: UserId,
    manager: UserId,
    staff: UserId,
    outsider: UserId,
    customer: UserId,
    unrelated: UserId,
    store: StoreId,
    other_store: StoreId,
    product: ProductId,
    other_product: ProductId,
    quote: uuid::Uuid,
    service: uuid::Uuid,
    verifier: Arc<dyn AccessTokenVerifier>,
    commerce: crate::wiring::CommerceServices,
    events: Arc<Events>,
}
impl Fixture {
    async fn new(pool: &PgPool) -> Self {
        let [owner, manager, staff, outsider, customer, unrelated] =
            std::array::from_fn(|_| UserId::generate());
        let roles = vec![
            (owner, UserRole::Seller),
            (manager, UserRole::Seller),
            (staff, UserRole::Seller),
            (outsider, UserRole::Seller),
            (customer, UserRole::Buyer),
            (unrelated, UserRole::Buyer),
        ];
        for (i, (id, role)) in roles.iter().enumerate() {
            sqlx::query("INSERT INTO users(id,phone_number,role) VALUES($1,$2,$3)")
                .bind(id.as_uuid())
                .bind(format!("+23480800020{i:02}"))
                .bind(role.as_str())
                .execute(pool)
                .await
                .unwrap();
        }
        let store = StoreId::generate();
        let other_store = StoreId::generate();
        for (s, o) in [(store, owner), (other_store, outsider)] {
            sqlx::query("INSERT INTO stores(id,owner_user_id,name,store_type,status) VALUES($1,$2,'Shop','product','active')").bind(s.as_uuid()).bind(o.as_uuid()).execute(pool).await.unwrap();
            sqlx::query(
                "INSERT INTO store_team_members(store_id,user_id,role) VALUES($1,$2,'owner')",
            )
            .bind(s.as_uuid())
            .bind(o.as_uuid())
            .execute(pool)
            .await
            .unwrap();
        }
        for (u, r) in [(manager, "manager"), (staff, "staff")] {
            sqlx::query("INSERT INTO store_team_members(store_id,user_id,role) VALUES($1,$2,$3)")
                .bind(store.as_uuid())
                .bind(u.as_uuid())
                .bind(r)
                .execute(pool)
                .await
                .unwrap();
        }
        let conversation = uuid::Uuid::new_v4();
        sqlx::query(
            "INSERT INTO conversations(id,kind,creator_id,store_id) VALUES($1,'direct',$2,$3)",
        )
        .bind(conversation)
        .bind(customer.as_uuid())
        .bind(store.as_uuid())
        .execute(pool)
        .await
        .unwrap();
        for u in [owner, customer] {
            sqlx::query(
                "INSERT INTO conversation_participants(conversation_id,user_id) VALUES($1,$2)",
            )
            .bind(conversation)
            .bind(u.as_uuid())
            .execute(pool)
            .await
            .unwrap();
        }
        let product = ProductId::generate();
        let other_product = ProductId::generate();
        for (p, s) in [(product, store), (other_product, other_store)] {
            sqlx::query!("INSERT INTO products(id,store_id,name,price_amount,is_active) VALUES($1,$2,'Fabric',12.3456,true)",p.as_uuid(),s.as_uuid()).execute(pool).await.unwrap();
        }
        let category = uuid::Uuid::new_v4();
        let service = uuid::Uuid::new_v4();
        let quote = uuid::Uuid::new_v4();
        sqlx::query("INSERT INTO catalog_categories(id,name) VALUES($1,'Tailoring')")
            .bind(category)
            .execute(pool)
            .await
            .unwrap();
        sqlx::query!("INSERT INTO services(id,store_id,category_id,name,price_amount) VALUES($1,$2,$3,'Alteration',120.1234)",service,store.as_uuid(),category).execute(pool).await.unwrap();
        sqlx::query!("INSERT INTO service_quotes(id,service_id,store_id,vendor_user_id,customer_user_id,quoted_price,expires_at,created_at,updated_at) VALUES($1,$2,$3,$4,$5,150.1234,now()+interval '1 day',now(),now())",quote,service,store.as_uuid(),owner.as_uuid(),customer.as_uuid()).execute(pool).await.unwrap();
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
            unrelated,
            store,
            other_store,
            product,
            other_product,
            quote,
            service,
            verifier: Arc::new(Verifier(roles)),
            commerce,
            events,
        }
    }
    fn url(&self, store: StoreId, customer: UserId) -> String {
        format!("/v1/stores/{store}/customers/{customer}/cart")
    }
    fn vendor_events(&self) -> Vec<(UserId, StoreId, UserId)> {
        self.events
            .0
            .lock()
            .unwrap()
            .iter()
            .filter_map(|(recipient, event)| match event {
                RealtimeEvent::VendorCartUpdated {
                    store_id,
                    customer_user_id,
                } => Some((*recipient, *store_id, *customer_user_id)),
                _ => None,
            })
            .collect()
    }
}
fn auth(req: test::TestRequest, actor: UserId) -> test::TestRequest {
    req.insert_header(("Authorization", format!("Bearer {actor}")))
}

#[sqlx::test(migrations = "../../migrations")]
async fn vendor_cart_http_scopes_sync_and_invalidates_after_mutations(pool: PgPool) {
    let f = Fixture::new(&pool).await;
    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(f.verifier.clone()))
            .app_data(web::Data::new(f.commerce.get_vendor_cart.clone()))
            .app_data(web::Data::new(f.commerce.get_cart.clone()))
            .app_data(web::Data::new(f.commerce.add_to_cart.clone()))
            .app_data(web::Data::new(f.commerce.set_cart_item_quantity.clone()))
            .app_data(web::Data::new(f.commerce.remove_from_cart.clone()))
            .app_data(web::Data::new(f.commerce.clear_cart.clone()))
            .configure(super::configure),
    )
    .await;
    for p in [f.product, f.other_product] {
        let req = auth(
            test::TestRequest::post()
                .uri("/v1/cart/items")
                .set_json(json!({"product_id":p,"quantity":2})),
            f.customer,
        );
        assert_eq!(
            test::call_service(&app, req.to_request()).await.status(),
            200
        );
    }
    assert_eq!(f.vendor_events().len(), 2);
    for (u, s, c) in f.vendor_events() {
        assert!([f.owner, f.manager].contains(&u));
        assert_eq!(s, f.store);
        assert_eq!(c, f.customer);
    }
    let response = test::call_service(
        &app,
        auth(
            test::TestRequest::get().uri(&f.url(f.store, f.customer)),
            f.manager,
        )
        .to_request(),
    )
    .await;
    assert_eq!(response.status(), 200);
    assert_eq!(response.headers().get("Cache-Control").unwrap(), "no-store");
    let body: Value = test::read_body_json(response).await;
    assert_eq!(body["products"].as_array().unwrap().len(), 1);
    assert_eq!(body["products"][0]["product_id"], f.product.to_string());
    assert_eq!(body["products"][0]["unit_price"], "12.3456");
    assert_eq!(body["quotes"][0]["quoted_price"], "150.1234");
    assert!(body.get("cart_id").is_none());
    let req = auth(
        test::TestRequest::delete().uri(&format!("/v1/cart/items/{}", f.product)),
        f.customer,
    );
    assert_eq!(
        test::call_service(&app, req.to_request()).await.status(),
        200
    );
    assert_eq!(f.vendor_events().len(), 4);
    let body: Value = test::call_and_read_body_json(
        &app,
        auth(
            test::TestRequest::get().uri(&f.url(f.store, f.customer)),
            f.owner,
        )
        .to_request(),
    )
    .await;
    assert!(body["products"].as_array().unwrap().is_empty());
    // Empty current selections preserve authorized sync and do not expose other stores.
    assert_eq!(body["quotes"].as_array().unwrap().len(), 1);
    assert_eq!(
        test::call_service(
            &app,
            auth(test::TestRequest::delete().uri("/v1/cart"), f.customer).to_request()
        )
        .await
        .status(),
        200
    );
    let body: Value = test::call_and_read_body_json(
        &app,
        auth(test::TestRequest::get().uri("/v1/cart"), f.customer).to_request(),
    )
    .await;
    assert!(body["lines"].as_array().unwrap().is_empty());
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM service_quotes WHERE id=$1 AND expires_at>now()")
            .bind(f.quote)
            .fetch_one(&pool)
            .await
            .unwrap();
    assert_eq!(count, 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn vendor_cart_http_rejects_bola_and_quote_dismissal_binds_customer(pool: PgPool) {
    let f = Fixture::new(&pool).await;
    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(f.verifier.clone()))
            .app_data(web::Data::new(f.commerce.get_vendor_cart.clone()))
            .app_data(web::Data::new(f.commerce.dismiss_quote.clone()))
            .configure(super::configure),
    )
    .await;
    let url = f.url(f.store, f.customer);
    assert_eq!(
        test::call_service(&app, test::TestRequest::get().uri(&url).to_request())
            .await
            .status(),
        401
    );
    assert_eq!(
        test::call_service(
            &app,
            test::TestRequest::get()
                .uri(&url)
                .insert_header(("Authorization", "Bearer invalid"))
                .to_request()
        )
        .await
        .status(),
        401
    );
    for actor in [f.staff, f.outsider, f.customer] {
        assert_eq!(
            test::call_service(
                &app,
                auth(test::TestRequest::get().uri(&url), actor).to_request()
            )
            .await
            .status(),
            403
        );
    }
    for (s, c) in [
        (f.other_store, f.customer),
        (f.store, f.unrelated),
        (f.store, f.owner),
    ] {
        assert_eq!(
            test::call_service(
                &app,
                auth(test::TestRequest::get().uri(&f.url(s, c)), f.owner).to_request()
            )
            .await
            .status(),
            403
        );
    }
    let quote_url = format!("/v1/service-quotes/{}", f.quote);
    for actor in [f.owner, f.unrelated] {
        assert_eq!(
            test::call_service(
                &app,
                auth(test::TestRequest::delete().uri(&quote_url), actor).to_request()
            )
            .await
            .status(),
            403
        );
    }
    for _ in 0..2 {
        assert_eq!(
            test::call_service(
                &app,
                auth(test::TestRequest::delete().uri(&quote_url), f.customer).to_request()
            )
            .await
            .status(),
            200
        );
    }
    let body: Value = test::call_and_read_body_json(
        &app,
        auth(test::TestRequest::get().uri(&url), f.owner).to_request(),
    )
    .await;
    assert!(body["quotes"].as_array().unwrap().is_empty());
    assert_eq!(f.vendor_events().len(), 4);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM service_quotes WHERE id=$1")
        .bind(f.quote)
        .fetch_one(&pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
    sqlx::query("DELETE FROM store_team_members WHERE store_id=$1 AND user_id=$2")
        .bind(f.store.as_uuid())
        .bind(f.manager.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        test::call_service(
            &app,
            auth(test::TestRequest::get().uri(&url), f.manager).to_request()
        )
        .await
        .status(),
        403
    );
    sqlx::query("DELETE FROM conversation_participants WHERE user_id=$1")
        .bind(f.customer.as_uuid())
        .execute(&pool)
        .await
        .unwrap();
    assert_eq!(
        test::call_service(
            &app,
            auth(test::TestRequest::get().uri(&url), f.owner).to_request()
        )
        .await
        .status(),
        403
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn vendor_quote_updates_follow_persistence_even_if_chat_fails(pool: PgPool) {
    let f = Fixture::new(&pool).await;
    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(f.verifier.clone()))
            .app_data(web::Data::new(f.commerce.submit_quote.clone()))
            .app_data(web::Data::new(f.commerce.get_vendor_cart.clone()))
            .configure(super::configure),
    )
    .await;
    sqlx::query("ALTER TABLE messages ADD CONSTRAINT reject_test_notices CHECK (body = '')")
        .execute(&pool)
        .await
        .unwrap();
    let req = auth(
        test::TestRequest::post()
            .uri(&format!("/v1/services/{}/quotes", f.service))
            .set_json(json!({"customer_user_id":f.customer,"quoted_price":"250.4321"})),
        f.manager,
    );
    assert_eq!(
        test::call_service(&app, req.to_request()).await.status(),
        500
    );
    assert_eq!(f.vendor_events().len(), 2);
    let body: Value = test::call_and_read_body_json(
        &app,
        auth(
            test::TestRequest::get().uri(&f.url(f.store, f.customer)),
            f.owner,
        )
        .to_request(),
    )
    .await;
    assert_eq!(body["quotes"][0]["quoted_price"], "250.4321");
    assert_eq!(body["quotes"][0]["id"], f.quote.to_string());
    sqlx::query("ALTER TABLE messages DROP CONSTRAINT reject_test_notices")
        .execute(&pool)
        .await
        .unwrap();
    let req = auth(
        test::TestRequest::post()
            .uri(&format!("/v1/services/{}/quotes", f.service))
            .set_json(json!({"customer_user_id":f.customer,"quoted_price":"275.1234"})),
        f.manager,
    );
    assert_eq!(
        test::call_service(&app, req.to_request()).await.status(),
        200
    );
    assert_eq!(f.vendor_events().len(), 4);
}

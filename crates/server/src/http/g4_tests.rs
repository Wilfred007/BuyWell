// Included at the end of http::tests so its OTP fixtures remain private.
mod g4_http_tests {
    use super::*;
    use kudicall_domain::calls::port::CallRepository;

    macro_rules! g4_json {
        ($app:expr, $token:expr, $method:ident, $uri:expr, $body:expr, $status:expr) => {{
            let request = test::TestRequest::$method()
                .uri(&$uri)
                .insert_header(("Authorization", format!("Bearer {}", $token)))
                .set_json($body)
                .to_request();
            let response = test::call_service(&$app, request).await;
            assert_eq!(response.status(), $status);
            test::read_body_json::<serde_json::Value, _>(response).await
        }};
    }

    async fn g4_user(pool: &PgPool, phone: &str) -> kudicall_common::UserId {
        let id: uuid::Uuid = sqlx::query_scalar("SELECT id FROM users WHERE phone_number=$1")
            .bind(phone)
            .fetch_one(pool)
            .await
            .unwrap();
        kudicall_common::UserId::from_uuid(id)
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn g4_calculator_http_enforces_identity_payload_and_accepted_state(pool: PgPool) {
        use kudicall_app::calls::{
            share_calculator::ShareCalculator, update_questionnaire::UpdateQuestionnaire,
        };
        use kudicall_domain::calls::{Call, CallType, DispatchKind};
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let calls = Arc::new(kudicall_infra::postgres::calls::PgCallRepository::new(
            pool.clone(),
        ));
        let realtime = Arc::new(kudicall_infra::redis::realtime::NoopRealtimePublisher);
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(Arc::new(ShareCalculator::new(
                    calls.clone(),
                    realtime.clone(),
                ))))
                .app_data(Data::new(Arc::new(UpdateQuestionnaire::new(
                    calls.clone(),
                    realtime,
                ))))
                .configure(configure),
        )
        .await;
        let caller_token = access_token_for!(app, sent, "+2348070020001");
        let winner_token = access_token_for!(app, sent, "+2348070020002");
        let loser_token = access_token_for!(app, sent, "+2348070020003");
        let caller = g4_user(&pool, "+2348070020001").await;
        let winner = g4_user(&pool, "+2348070020002").await;
        let loser = g4_user(&pool, "+2348070020003").await;
        let store = uuid::Uuid::new_v4();
        sqlx::query("INSERT INTO stores(id,owner_user_id,name,store_type) VALUES($1,$2,'G4 Calls','product')")
            .bind(store).bind(winner.as_uuid()).execute(&pool).await.unwrap();
        let now = chrono::Utc::now();
        let mut call = Call::new(
            kudicall_common::CallId::generate(),
            caller,
            DispatchKind::StoreFanout {
                store_id: kudicall_common::StoreId::from_uuid(store),
                callee_user_id: winner,
            },
            CallType::Audio,
            "g4-calculator-accepted".into(),
            now,
        );
        call.accept(now).unwrap();
        calls.create(&call).await.unwrap();
        let mut lost = call.clone();
        lost.id = kudicall_common::CallId::generate();
        lost.dispatch = DispatchKind::StoreFanout {
            store_id: kudicall_common::StoreId::from_uuid(store),
            callee_user_id: loser,
        };
        lost.status = kudicall_domain::calls::CallStatus::Ringing;
        lost.accepted_at = None;
        lost.miss(None, now).unwrap();
        calls.create(&lost).await.unwrap();
        let uri = format!("/v1/calls/{}/calculator", call.channel_id);
        let payload = serde_json::json!({"expression":"12 + 3","result":"15"});
        let response = test::call_service(
            &app,
            test::TestRequest::post()
                .uri(&uri)
                .set_json(&payload)
                .to_request(),
        )
        .await;
        assert_eq!(response.status(), 401);
        for token in [&caller_token, &winner_token] {
            let response = test::call_service(
                &app,
                test::TestRequest::post()
                    .uri(&uri)
                    .insert_header(("Authorization", format!("Bearer {token}")))
                    .set_json(&payload)
                    .to_request(),
            )
            .await;
            assert_eq!(response.status(), 204);
            assert!(test::read_body(response).await.is_empty());
        }
        let denied = g4_json!(app, loser_token, post, uri.clone(), &payload, 403);
        assert_eq!(denied["code"], "call.not_participant");
        for injected in ["sender_name", "sender_user_id", "channel_id"] {
            let mut body = payload.clone();
            body[injected] = serde_json::json!("forged");
            g4_json!(app, caller_token, post, uri.clone(), body, 400);
        }
        for body in [
            serde_json::json!({"expression":" ","result":"15"}),
            serde_json::json!({"expression":"x".repeat(513),"result":"15"}),
            serde_json::json!({"expression":"12","result":"x".repeat(129)}),
        ] {
            g4_json!(app, caller_token, post, uri.clone(), body, 422);
        }
        let ringing = Call::new(
            kudicall_common::CallId::generate(),
            caller,
            DispatchKind::Direct {
                callee_user_id: winner,
            },
            CallType::Audio,
            "g4-calculator-ringing".into(),
            now,
        );
        calls.create(&ringing).await.unwrap();
        let denied = g4_json!(
            app,
            caller_token,
            post,
            format!("/v1/calls/{}/calculator", ringing.channel_id),
            &payload,
            409
        );
        assert_eq!(denied["code"], "call.not_accepted");
        call.end(caller, Some(1), now).unwrap();
        sqlx::query("UPDATE call_sessions SET status='ended',ended_at=$2,ended_by=$3,duration_seconds=1 WHERE id=$1")
            .bind(call.id.as_uuid()).bind(now).bind(caller.as_uuid())
            .execute(&pool)
            .await
            .unwrap();
        let questionnaire = serde_json::json!({"questionnaire":{
            "intent_type":"ready_to_buy", "request_description":"A detailed request for inspection and repair of the electrical installation in my home, including replacement of broken circuit breakers today.",
            "urgency_level":"very_urgent", "is_one_time":true, "location_type":"home", "frequency_type":"once", "images":[]
        }});
        g4_json!(
            app,
            caller_token,
            put,
            format!("/v1/calls/{}/questionnaire", call.channel_id),
            questionnaire,
            409
        );
        assert!(calls
            .find_by_channel_id(&call.channel_id)
            .await
            .unwrap()
            .iter()
            .all(|row| row.questionnaire.is_none()));
    }

    #[sqlx::test(migrations = "../../migrations")]
    async fn g4_product_cards_http_snapshots_cart_revisions_and_history(pool: PgPool) {
        let sent = Arc::new(Mutex::new(Vec::new()));
        let svc = build_use_cases(pool.clone(), sent.clone());
        let messaging = crate::wiring::build_messaging(
            pool.clone(),
            Arc::new(kudicall_infra::redis::realtime::NoopRealtimePublisher),
            Arc::new(kudicall_infra::redis::messaging::NoopLocationUpdateStore),
            crate::wiring::build_promotion(pool.clone()).record_activity,
            Arc::new(kudicall_app::messaging::testing::FakeSfuProvider::default()),
        );
        let app = test::init_service(
            App::new()
                .app_data(Data::new(svc.request_otp.clone()))
                .app_data(Data::new(svc.verify_otp.clone()))
                .app_data(Data::new(svc.access_verifier.clone()))
                .app_data(Data::new(messaging.create_direct_conversation.clone()))
                .app_data(Data::new(messaging.create_group_conversation.clone()))
                .app_data(Data::new(messaging.list_messages.clone()))
                .app_data(Data::new(messaging.product_cards.clone()))
                .configure(configure),
        )
        .await;
        let buyer_token = access_token_for!(app, sent, "+2348070020011");
        let vendor_token = access_token_for!(app, sent, "+2348070020012");
        let stranger_token = access_token_for!(app, sent, "+2348070020013");
        let buyer = g4_user(&pool, "+2348070020011").await;
        let vendor = g4_user(&pool, "+2348070020012").await;
        let store = uuid::Uuid::new_v4();
        let product = uuid::Uuid::new_v4();
        let cart = uuid::Uuid::new_v4();
        sqlx::query("INSERT INTO stores(id,owner_user_id,name,store_type) VALUES($1,$2,'G4 Shop','product')")
            .bind(store).bind(vendor.as_uuid()).execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO store_team_members(store_id,user_id,role) VALUES($1,$2,'owner')")
            .bind(store)
            .bind(vendor.as_uuid())
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query!("INSERT INTO products(id,store_id,name,description,price_amount) VALUES($1,$2,'Canonical Chair','Catalog description',1250.2500)", product,store)
            .execute(&pool).await.unwrap();
        sqlx::query("INSERT INTO carts(id,buyer_user_id) VALUES($1,$2)")
            .bind(cart)
            .bind(buyer.as_uuid())
            .execute(&pool)
            .await
            .unwrap();
        sqlx::query("INSERT INTO cart_items(cart_id,product_id,quantity) VALUES($1,$2,3)")
            .bind(cart)
            .bind(product)
            .execute(&pool)
            .await
            .unwrap();
        let conversation = g4_json!(
            app,
            buyer_token,
            post,
            "/v1/messaging/conversations",
            serde_json::json!({"kind":"direct","other_user_id":vendor.to_string()}),
            201
        );
        let conversation_id = conversation["id"].as_str().unwrap();
        sqlx::query("UPDATE conversations SET store_id=$2 WHERE id=$1")
            .bind(uuid::Uuid::parse_str(conversation_id).unwrap())
            .bind(store)
            .execute(&pool)
            .await
            .unwrap();
        let shared_uri = format!("/v1/messaging/conversations/{conversation_id}/shared-products");
        let cart_uri = format!("/v1/messaging/conversations/{conversation_id}/cart-products");
        let body = serde_json::json!({"product_id":product});
        for uri in [&shared_uri, &cart_uri] {
            assert_eq!(
                test::call_service(
                    &app,
                    test::TestRequest::post()
                        .uri(uri)
                        .set_json(&body)
                        .to_request()
                )
                .await
                .status(),
                401
            );
        }
        for field in [
            "unit_price",
            "price",
            "sender_id",
            "quantity",
            "product_name",
        ] {
            let mut forged = body.clone();
            forged[field] = serde_json::json!("forged");
            g4_json!(app, vendor_token, post, shared_uri.clone(), forged, 400);
        }
        g4_json!(app, stranger_token, post, shared_uri.clone(), &body, 404);
        g4_json!(app, buyer_token, post, shared_uri.clone(), &body, 422);
        let other_store = uuid::Uuid::new_v4();
        let other_product = uuid::Uuid::new_v4();
        sqlx::query("INSERT INTO stores(id,owner_user_id,name,store_type) VALUES($1,$2,'Other Shop','product')")
            .bind(other_store).bind(vendor.as_uuid()).execute(&pool).await.unwrap();
        sqlx::query!("INSERT INTO products(id,store_id,name,price_amount) VALUES($1,$2,'Wrong Store Item',100.0000)", other_product, other_store)
            .execute(&pool).await.unwrap();
        g4_json!(
            app,
            vendor_token,
            post,
            shared_uri.clone(),
            serde_json::json!({"product_id":other_product}),
            403
        );
        let shared = g4_json!(app, vendor_token, post, shared_uri.clone(), &body, 201);
        assert_eq!(shared["content"]["type"], "product_card");
        assert_eq!(shared["content"]["kind"], "shared_product");
        assert_eq!(shared["content"]["unit_price"], "1250.25");
        assert_eq!(shared["content"]["product_name"], "Canonical Chair");
        assert_eq!(shared["sender_id"], vendor.to_string());
        let cart_card = g4_json!(app, buyer_token, post, cart_uri, &body, 201);
        assert_eq!(cart_card["content"]["quantity"], 3);
        assert_eq!(cart_card["content"]["kind"], "cart_product");
        let message_id = uuid::Uuid::parse_str(cart_card["id"].as_str().unwrap()).unwrap();
        let sync_uri = format!("/v1/messaging/messages/{message_id}/cart-sync");
        g4_json!(
            app,
            vendor_token,
            post,
            sync_uri.clone(),
            serde_json::json!({}),
            404
        );
        g4_json!(
            app,
            buyer_token,
            post,
            sync_uri.clone(),
            serde_json::json!({"quantity":99}),
            400
        );
        sqlx::query!(
            "UPDATE products SET price_amount=1500.5000,name='Updated Chair' WHERE id=$1",
            product
        )
        .execute(&pool)
        .await
        .unwrap();
        sqlx::query("UPDATE cart_items SET quantity=5 WHERE cart_id=$1 AND product_id=$2")
            .bind(cart)
            .bind(product)
            .execute(&pool)
            .await
            .unwrap();
        let synced = g4_json!(
            app,
            buyer_token,
            post,
            sync_uri.clone(),
            serde_json::json!({}),
            200
        );
        assert_eq!(synced["content"]["quantity"], 5);
        assert_eq!(synced["content"]["unit_price"], "1500.50");
        sqlx::query("DELETE FROM cart_items WHERE cart_id=$1 AND product_id=$2")
            .bind(cart)
            .bind(product)
            .execute(&pool)
            .await
            .unwrap();
        let removed = g4_json!(app, buyer_token, post, sync_uri, serde_json::json!({}), 200);
        assert_eq!(removed["content"]["status"], "removed");
        assert_eq!(removed["content"]["quantity"], 5);
        let revisions = sqlx::query!("SELECT unit_price,quantity,status FROM product_card_revisions WHERE message_id=$1 ORDER BY id", message_id)
            .fetch_all(&pool).await.unwrap();
        assert_eq!(revisions.len(), 2);
        assert_eq!(
            revisions[0].unit_price,
            rust_decimal::Decimal::new(125025, 2)
        );
        assert_eq!(revisions[0].quantity, 3);
        assert_eq!(revisions[1].quantity, 5);
        // Retained chat content survives canonical listing deletion.
        sqlx::query("DELETE FROM products WHERE id=$1")
            .bind(product)
            .execute(&pool)
            .await
            .unwrap();
        let request = test::TestRequest::get()
            .uri(&format!(
                "/v1/messaging/conversations/{conversation_id}/messages"
            ))
            .insert_header(("Authorization", format!("Bearer {buyer_token}")))
            .to_request();
        let response = test::call_service(&app, request).await;
        assert_eq!(response.status(), 200);
        let history: serde_json::Value = test::read_body_json(response).await;
        let messages = history["messages"].as_array().unwrap();
        assert_eq!(messages.len(), 2);
        let retained_shared = messages
            .iter()
            .find(|message| message["id"] == shared["id"])
            .unwrap();
        assert_eq!(retained_shared["content"]["unit_price"], "1250.25");
        assert_eq!(
            retained_shared["content"]["product_name"],
            "Canonical Chair"
        );
        let retained_cart = messages
            .iter()
            .find(|message| message["id"] == cart_card["id"])
            .unwrap();
        assert_eq!(retained_cart["content"]["status"], "removed");
    }
}

use super::*;
use actix_web::{body::MessageBody, test, App, FromRequest};
use futures_util::{future::poll_fn, FutureExt};
use kudicall_common::UserId;
use kudicall_domain::{
    error::DomainError,
    identity::{UserRole, VerifiedAccess},
};

fn handshake(uri: &str) -> test::TestRequest {
    test::TestRequest::get()
        .uri(uri)
        .insert_header(("connection", "upgrade"))
        .insert_header(("upgrade", "websocket"))
        .insert_header(("sec-websocket-version", "13"))
        .insert_header(("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==")) // gitleaks:allow -- RFC 6455 public handshake example
}

#[actix_web::test]
async fn legacy_start_call_tags_reach_the_dispatcher() {
    for tag in ["StartCall", "start_call", "startCall"] {
        let (req, mut payload) = handshake("/v1/ws").to_http_parts();
        let (response, mut session, _) = actix_ws::handle(
            &req,
            web::Payload::from_request(&req, &mut payload)
                .await
                .unwrap(),
        )
        .unwrap();
        let mut body = Box::pin(response.into_body());
        let text = serde_json::json!({"type": tag, "id_type": "callee_id"});
        let mut heartbeat = Instant::now() - CLIENT_TIMEOUT - Duration::from_secs(1);
        dispatch_text(
            UserId::generate(),
            text.to_string().as_bytes(),
            &mut session,
            None,
            None,
            None,
            &mut heartbeat,
        )
        .await
        .unwrap();
        let bytes = poll_fn(|cx| body.as_mut().poll_next(cx))
            .await
            .unwrap()
            .unwrap();
        assert!(
            String::from_utf8_lossy(&bytes).contains("request.unsupported"),
            "{tag}"
        );
    }
}

struct Principal(UserId);
impl AccessTokenVerifier for Principal {
    fn verify(&self, token: &str) -> Result<VerifiedAccess, DomainError> {
        if token == "accepted-by-test-verifier" {
            Ok(VerifiedAccess {
                user_id: self.0,
                role: UserRole::Buyer,
            })
        } else {
            Err(DomainError::InvalidAccessToken)
        }
    }
}

#[actix_web::test]
async fn query_actor_cannot_replace_missing_or_rejected_credentials() {
    let registry = Arc::new(Registry::default());
    let verifier: Arc<dyn AccessTokenVerifier> = Arc::new(Principal(UserId::generate()));
    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(verifier))
            .app_data(web::Data::from(registry.clone()))
            .route("/v1/ws", web::get().to(ws_route)),
    )
    .await;
    for token in ["", "&token=rejected", "&token="] {
        let uri = format!("/v1/ws?user_id={}{token}", UserId::generate());
        let response = test::call_service(&app, handshake(&uri).to_request()).await;
        assert_eq!(response.status(), 401);
        assert!(registry.all_sessions().is_empty());
    }
}

#[actix_web::test]
async fn conflicting_query_actor_cannot_receive_the_authenticated_sessions_events() {
    let actor = UserId::generate();
    let claimed = UserId::generate();
    let registry = Arc::new(Registry::default());
    let verifier: Arc<dyn AccessTokenVerifier> = Arc::new(Principal(actor));
    let app = test::init_service(
        App::new()
            .app_data(web::Data::new(verifier))
            .app_data(web::Data::from(registry.clone()))
            .route("/v1/ws", web::get().to(ws_route)),
    )
    .await;
    let uri = format!("/v1/ws?token=accepted-by-test-verifier&user_id={claimed}");
    let response = test::call_service(&app, handshake(&uri).to_request()).await;
    assert_eq!(response.status(), 101);
    let mut body = Box::pin(response.into_body());
    let event = WsOutgoingMessage::command_error("identity-probe", "probe");
    registry.send_to(claimed, &event).await;
    assert!(poll_fn(|cx| body.as_mut().poll_next(cx))
        .now_or_never()
        .is_none());
    registry.send_to(actor, &event).await;
    let bytes = poll_fn(|cx| body.as_mut().poll_next(cx))
        .await
        .unwrap()
        .unwrap();
    assert!(String::from_utf8_lossy(&bytes).contains("identity-probe"));
}

#[actix_web::test]
async fn json_heartbeats_refresh_an_expired_deadline_and_are_acknowledged() {
    for tag in ["heartbeat", "Heartbeat"] {
        let (req, mut payload) = handshake("/v1/ws").to_http_parts();
        let (response, mut session, _) = actix_ws::handle(
            &req,
            web::Payload::from_request(&req, &mut payload)
                .await
                .unwrap(),
        )
        .unwrap();
        let mut body = Box::pin(response.into_body());
        let text = serde_json::json!({"type": tag, "timestamp": 123, "user_id": "ignored"});
        let mut heartbeat = Instant::now() - CLIENT_TIMEOUT - Duration::from_secs(1);
        dispatch_text(
            UserId::generate(),
            text.to_string().as_bytes(),
            &mut session,
            None,
            None,
            None,
            &mut heartbeat,
        )
        .await
        .unwrap();
        assert!(heartbeat.elapsed() < CLIENT_TIMEOUT);
        let bytes = poll_fn(|cx| body.as_mut().poll_next(cx))
            .await
            .unwrap()
            .unwrap();
        let start = bytes.iter().position(|b| *b == b'{').unwrap();
        let reply: serde_json::Value = serde_json::from_slice(&bytes[start..]).unwrap();
        assert_eq!(reply, serde_json::json!({"type": "HeartbeatAck"}), "{tag}");
    }
}

#[actix_web::test]
async fn malformed_and_unsupported_messages_do_not_extend_the_deadline() {
    for (text, code) in [
        ("not json", "request.malformed"),
        (
            r#"{"type":"heartbeat", "type":"unknown"}"#,
            "request.malformed",
        ),
        (r#"{"type":"unknown"}"#, "request.malformed"),
        (r#"{"type":"StartCall","id_type":4}"#, "request.malformed"),
        (
            r#"{"type":"StartCall","id_type":"store_id"}"#,
            "request.unsupported",
        ),
    ] {
        let (req, mut payload) = handshake("/v1/ws").to_http_parts();
        let (response, mut session, _) = actix_ws::handle(
            &req,
            web::Payload::from_request(&req, &mut payload)
                .await
                .unwrap(),
        )
        .unwrap();
        let mut body = Box::pin(response.into_body());
        let expired = Instant::now() - CLIENT_TIMEOUT - Duration::from_secs(1);
        let mut heartbeat = expired;
        dispatch_text(
            UserId::generate(),
            text.as_bytes(),
            &mut session,
            None,
            None,
            None,
            &mut heartbeat,
        )
        .await
        .unwrap();
        assert_eq!(heartbeat, expired);
        let bytes = poll_fn(|cx| body.as_mut().poll_next(cx))
            .await
            .unwrap()
            .unwrap();
        assert!(String::from_utf8_lossy(&bytes).contains(code), "{text}");
    }
}

use chrono::{DateTime, Utc};
use kudicall_domain::{
    calls::{
        port::{
            ClaimAndReserveSimOutcome, OfflineCallClaimOutcome, OfflineContactCallRepository,
            PstnDispatchGuard,
        },
        OfflineContactCall,
    },
    identity::PhoneNumber,
};
use std::sync::Mutex;

#[derive(Default)]
struct CallProbe(Mutex<Vec<UserId>>);

#[async_trait::async_trait]
impl PstnDispatchGuard for CallProbe {
    async fn claim_registered_call(
        &self,
        _: &str,
        _: UserId,
        _: UserId,
        _: &str,
        _: &str,
    ) -> Result<OfflineCallClaimOutcome, DomainError> {
        panic!("wrong call path")
    }

    async fn claim_and_reserve(
        &self,
        _: &str,
        _: UserId,
    ) -> Result<ClaimAndReserveSimOutcome, DomainError> {
        panic!("wrong call path")
    }
    async fn claim_offline_call(
        &self,
        _: &str,
        caller: UserId,
        _: &str,
        _: &str,
    ) -> Result<OfflineCallClaimOutcome, DomainError> {
        self.0.lock().unwrap().push(caller);
        Ok(OfflineCallClaimOutcome::NoSimAvailable)
    }
}

#[async_trait::async_trait]
impl OfflineContactCallRepository for CallProbe {
    async fn belongs_to_active_user(&self, _: &PhoneNumber) -> Result<bool, DomainError> {
        Ok(false)
    }
    async fn create(&self, _: &OfflineContactCall) -> Result<(), DomainError> {
        panic!("no SIM reserved")
    }
    async fn find_by_room(&self, _: &str) -> Result<Option<OfflineContactCall>, DomainError> {
        panic!("unexpected read")
    }
    async fn mark_accepted(&self, _: &str, _: DateTime<Utc>) -> Result<bool, DomainError> {
        panic!("unexpected transition")
    }
    async fn mark_ended(
        &self,
        _: &str,
        _: &str,
        _: DateTime<Utc>,
    ) -> Result<Option<OfflineContactCall>, DomainError> {
        panic!("unexpected transition")
    }
    async fn caller_display_name(&self, _: UserId) -> Result<String, DomainError> {
        panic!("unexpected read")
    }
}

#[actix_web::test]
async fn payload_actor_claims_never_reach_the_call_guard() {
    let actor = UserId::generate();
    let probe = Arc::new(CallProbe::default());
    let clock = Arc::new(kudicall_common::SystemClock);
    let uc = Arc::new(StartOfflineContactCall::new(
        probe.clone(),
        probe.clone(),
        probe.clone(),
        clock,
    ));
    for tag in ["StartCall", "start_call", "startCall"] {
        for claimed in [
            serde_json::json!(UserId::generate()),
            serde_json::json!("not-a-uuid"),
            serde_json::json!(42),
        ] {
            let (req, mut payload) = handshake("/v1/ws").to_http_parts();
            let (response, mut session, _) = actix_ws::handle(
                &req,
                web::Payload::from_request(&req, &mut payload)
                    .await
                    .unwrap(),
            )
            .unwrap();
            let mut body = Box::pin(response.into_body());
            let text = serde_json::json!({"type": tag, "id_type": "phone_number", "callee_id": "+2348012345678", "caller_id": claimed, "user_id": claimed});
            let mut heartbeat = Instant::now();
            dispatch_text(
                actor,
                text.to_string().as_bytes(),
                &mut session,
                Some(&uc),
                None,
                None,
                &mut heartbeat,
            )
            .await
            .unwrap();
            let bytes = poll_fn(|cx| body.as_mut().poll_next(cx))
                .await
                .unwrap()
                .unwrap();
            assert!(String::from_utf8_lossy(&bytes).contains("call.offline_rejected"));
        }
    }
    assert_eq!(*probe.0.lock().unwrap(), vec![actor; 9]);
}

#[async_trait::async_trait]
impl kudicall_domain::calls::port::SfuProvider for CallProbe {
    async fn mint_room_token(&self, _: &str, _: &str) -> Result<String, DomainError> {
        panic!("no SIM reserved")
    }
    fn server_url(&self) -> String {
        panic!("no SIM reserved")
    }
    async fn dial_out_pstn(&self, _: &str, _: &str, _: &str) -> Result<String, DomainError> {
        panic!("no SIM reserved")
    }
    async fn end_room(&self, _: &str) -> Result<(), DomainError> {
        panic!("unexpected termination")
    }
}

mod custom_frames {
    use std::sync::Mutex;

    use actix_web::body::MessageBody as _;
    use chrono::{DateTime, TimeZone, Utc};
    use kudicall_app::messaging::acknowledge_delivery::AcknowledgeDelivery;
    use kudicall_app::messaging::testing::{
        FakeConversationRepository, FakeRealtimePublisher, FakeReceiptRepository, SharedStore,
        Store,
    };
    use kudicall_common::{Clock, ConversationId, MessageId};
    use kudicall_domain::messaging::{Conversation, Message, MessageBody};

    use super::*;

    struct FixedClock;
    impl Clock for FixedClock {
        fn now(&self) -> DateTime<Utc> {
            Utc.timestamp_opt(1_700_000_000, 0).unwrap()
        }
    }

    /// Sends `frame` through the real `dispatch_text` as `actor` and returns
    /// the single reply frame.
    async fn dispatch(
        actor: UserId,
        frame: &str,
        acknowledge: Option<&Arc<AcknowledgeDelivery>>,
    ) -> serde_json::Value {
        let (req, mut payload) = handshake("/v1/ws").to_http_parts();
        let (response, mut session, _) = actix_ws::handle(
            &req,
            web::Payload::from_request(&req, &mut payload)
                .await
                .unwrap(),
        )
        .unwrap();
        let mut body = Box::pin(response.into_body());
        let mut heartbeat = Instant::now();
        dispatch_text(
            actor,
            frame.as_bytes(),
            &mut session,
            None,
            acknowledge,
            None,
            &mut heartbeat,
        )
        .await
        .unwrap();
        let bytes = poll_fn(|cx| body.as_mut().poll_next(cx))
            .await
            .unwrap()
            .unwrap();
        // The body is the raw WebSocket frame: skip its 2- or 4-byte header.
        let start = bytes.iter().position(|b| *b == b'{').unwrap();
        serde_json::from_slice(&bytes[start..]).unwrap()
    }

    #[actix_web::test]
    async fn the_frontends_message_delivered_frame_is_routed_and_acknowledged() {
        let sender = UserId::generate();
        let recipient = UserId::generate();
        let conversation = ConversationId::generate();
        let now = FixedClock.now();
        let (c, participants) =
            Conversation::create_direct(conversation, sender, recipient, now).unwrap();
        let message = Message::new(
            MessageId::generate(),
            conversation,
            sender,
            MessageBody::parse("hello").unwrap(),
            now,
        );
        let message_id = message.id;
        let store: SharedStore = Arc::new(Mutex::new(Store {
            conversations: vec![c],
            participants: participants.to_vec(),
            messages: vec![message],
            ..Default::default()
        }));
        let uc = Arc::new(AcknowledgeDelivery::new(
            Arc::new(FakeConversationRepository {
                store: store.clone(),
            }),
            Arc::new(FakeReceiptRepository {
                store: store.clone(),
            }),
            Arc::new(FixedClock),
            Arc::new(FakeRealtimePublisher::default()),
        ));
        let frame = serde_json::json!({
            "type": "custom",
            "event_type": "message_delivered",
            "client_message_id": "mabc1234-x7p9q2rs",
            "payload": { "conversation_id": conversation, "message_ids": [message_id] },
        })
        .to_string();

        let reply = dispatch(recipient, &frame, Some(&uc)).await;

        assert_eq!(reply["type"], "CommandAck");
        assert_eq!(reply["data"]["client_message_id"], "mabc1234-x7p9q2rs");
        assert_eq!(store.lock().unwrap().receipts.len(), 1);
    }

    #[actix_web::test]
    async fn an_unknown_custom_command_is_refused_without_closing_anything() {
        let reply = dispatch(
            UserId::generate(),
            r#"{"type":"custom","event_type":"nope","client_message_id":"t1","payload":{}}"#,
            None,
        )
        .await;

        assert_eq!(reply["type"], "CommandError");
        assert_eq!(reply["code"], "request.unsupported");
        assert_eq!(reply["client_message_id"], "t1");
    }

    #[actix_web::test]
    async fn a_custom_frame_without_its_payload_is_malformed() {
        let reply = dispatch(
            UserId::generate(),
            r#"{"type":"custom","event_type":"message_delivered"}"#,
            None,
        )
        .await;

        assert_eq!(reply["code"], "request.malformed");
    }
}

mod presence_frames {
    use chrono::{Duration as ChronoDuration, TimeZone, Utc};
    use kudicall_app::messaging::testing::FakeRealtimePublisher;
    use kudicall_app::presence::check_online_status::CheckOnlineStatus;
    use kudicall_app::presence::publish_presence::PublishPresence;
    use kudicall_app::presence::record_activity::RecordActivity;
    use kudicall_app::presence::testing::{
        new_store, FakeLastSeenRepository, FakePresenceRelations, FakePresenceTracker,
        FakePresenceWatchers, SharedStore,
    };
    use kudicall_app::presence::view::PresenceView;
    use kudicall_common::TestClock;

    use super::*;

    struct Rig {
        store: SharedStore,
        clock: Arc<TestClock>,
        check: Arc<CheckOnlineStatus>,
        record: RecordActivity,
    }

    fn rig() -> Rig {
        let store = new_store();
        let clock = Arc::new(TestClock::new(Utc.timestamp_opt(1_800_000_000, 0).unwrap()));
        let tracker = Arc::new(FakePresenceTracker {
            store: store.clone(),
        });
        let last_seen = Arc::new(FakeLastSeenRepository {
            store: store.clone(),
        });
        let watchers = Arc::new(FakePresenceWatchers {
            store: store.clone(),
        });
        let view = Arc::new(PresenceView::new(
            Arc::new(FakePresenceRelations {
                store: store.clone(),
            }),
            tracker.clone(),
            last_seen.clone(),
            clock.clone(),
        ));
        let publish = Arc::new(PublishPresence::new(
            view.clone(),
            watchers.clone(),
            Arc::new(FakeRealtimePublisher::default()),
        ));
        Rig {
            check: Arc::new(CheckOnlineStatus::new(view, watchers)),
            record: RecordActivity::new(tracker, last_seen, publish, clock.clone()),
            store,
            clock,
        }
    }

    /// Sends `frame` through the real `dispatch_text` as `viewer`, returning the
    /// reply and whether the frame refreshed the idle deadline.
    async fn dispatch(
        viewer: UserId,
        frame: &str,
        check: Option<&Arc<CheckOnlineStatus>>,
    ) -> (serde_json::Value, bool) {
        let (req, mut payload) = handshake("/v1/ws").to_http_parts();
        let (response, mut session, _) = actix_ws::handle(
            &req,
            web::Payload::from_request(&req, &mut payload)
                .await
                .unwrap(),
        )
        .unwrap();
        let mut body = Box::pin(response.into_body());
        let expired = Instant::now() - CLIENT_TIMEOUT - Duration::from_secs(1);
        let mut heartbeat = expired;
        dispatch_text(
            viewer,
            frame.as_bytes(),
            &mut session,
            None,
            None,
            check,
            &mut heartbeat,
        )
        .await
        .unwrap();
        let bytes = poll_fn(|cx| body.as_mut().poll_next(cx))
            .await
            .unwrap()
            .unwrap();
        let start = bytes.iter().position(|b| *b == b'{').unwrap();
        (
            serde_json::from_slice(&bytes[start..]).unwrap(),
            heartbeat != expired,
        )
    }

    fn bare(target: UserId) -> String {
        serde_json::json!({ "check_online_status": { "user_id": target } }).to_string()
    }

    #[actix_web::test]
    async fn the_frontends_bare_frame_gets_an_offline_snapshot_with_last_seen() {
        let rig = rig();
        let (viewer, target) = (UserId::generate(), UserId::generate());
        rig.store.lock().unwrap().share_conversation(viewer, target);
        let conn = uuid::Uuid::new_v4();
        rig.record.connect(target, conn).await.unwrap();
        rig.clock.advance(ChronoDuration::seconds(20));
        rig.record.touch(target, conn).await.unwrap();
        rig.record.disconnect(target, conn).await.unwrap();

        let (reply, refreshed) = dispatch(viewer, &bare(target), Some(&rig.check)).await;

        assert_eq!(reply["type"], "UserOnlineStatus");
        assert_eq!(reply["data"]["user_id"], target.to_string());
        assert_eq!(reply["data"]["is_online"], false);
        assert_eq!(reply["data"]["visibility"], "visible");
        assert_eq!(reply["data"]["last_seen_at"], "2027-01-15T08:00:20.000Z");
        assert!(refreshed, "a valid lookup counts as activity");
    }

    #[actix_web::test]
    async fn an_online_target_is_reported_online() {
        let rig = rig();
        let (viewer, target) = (UserId::generate(), UserId::generate());
        rig.store.lock().unwrap().share_conversation(viewer, target);
        rig.record
            .connect(target, uuid::Uuid::new_v4())
            .await
            .unwrap();
        let (reply, _) = dispatch(viewer, &bare(target), Some(&rig.check)).await;
        assert_eq!(reply["data"]["is_online"], true);
    }

    #[actix_web::test]
    async fn a_hidden_user_has_explicit_null_activity_keys() {
        let rig = rig();
        let (viewer, target) = (UserId::generate(), UserId::generate());
        rig.store.lock().unwrap().share_conversation(viewer, target);
        rig.store.lock().unwrap().sharing_off.insert(target);
        rig.record
            .connect(target, uuid::Uuid::new_v4())
            .await
            .unwrap();
        let (reply, _) = dispatch(viewer, &bare(target), Some(&rig.check)).await;
        let data = reply["data"].as_object().unwrap();
        assert_eq!(reply["data"]["visibility"], "hidden");
        // present and null, never missing and never the real value
        assert!(data.contains_key("is_online") && data["is_online"].is_null());
        assert!(data.contains_key("last_seen_at") && data["last_seen_at"].is_null());
    }

    #[actix_web::test]
    async fn the_custom_form_is_answered_and_correlated() {
        let rig = rig();
        let (viewer, target) = (UserId::generate(), UserId::generate());
        rig.store.lock().unwrap().share_conversation(viewer, target);
        let frame = serde_json::json!({
            "type": "custom",
            "event_type": "check_online_status",
            "client_message_id": "m1",
            "payload": { "user_id": target },
        })
        .to_string();
        let (reply, _) = dispatch(viewer, &frame, Some(&rig.check)).await;
        assert_eq!(reply["type"], "UserOnlineStatus");

        // and a refusal echoes the correlation fields
        let stranger = UserId::generate();
        let frame = serde_json::json!({
            "type": "custom",
            "event_type": "check_online_status",
            "client_message_id": "m2",
            "payload": { "user_id": stranger },
        })
        .to_string();
        let (reply, _) = dispatch(viewer, &frame, Some(&rig.check)).await;
        assert_eq!(reply["code"], "presence.not_permitted");
        assert_eq!(reply["client_message_id"], "m2");
        assert_eq!(reply["event_type"], "check_online_status");
    }

    #[actix_web::test]
    async fn a_user_with_no_shared_conversation_is_refused_without_detail() {
        let rig = rig();
        let (reply, refreshed) = dispatch(
            UserId::generate(),
            &bare(UserId::generate()),
            Some(&rig.check),
        )
        .await;
        assert_eq!(reply["type"], "CommandError");
        assert_eq!(reply["code"], "presence.not_permitted");
        assert!(refreshed, "a well-formed command still counts as activity");
    }

    #[actix_web::test]
    async fn a_bad_user_id_is_a_validation_error_and_does_not_extend_the_deadline() {
        let rig = rig();
        let (reply, refreshed) = dispatch(
            UserId::generate(),
            r#"{"check_online_status":{"user_id":"nope"}}"#,
            Some(&rig.check),
        )
        .await;
        assert_eq!(reply["code"], "request.validation");
        assert!(!refreshed);
    }

    #[actix_web::test]
    async fn without_the_presence_service_the_command_says_so() {
        let (reply, _) = dispatch(UserId::generate(), &bare(UserId::generate()), None).await;
        assert_eq!(reply["code"], "internal_error");
    }

    #[actix_web::test]
    async fn the_viewer_is_the_sockets_user_whatever_the_frame_claims() {
        let rig = rig();
        let (viewer, target, imposter) =
            (UserId::generate(), UserId::generate(), UserId::generate());
        // only the imposter shares a conversation with the target
        rig.store
            .lock()
            .unwrap()
            .share_conversation(imposter, target);
        let frame = serde_json::json!({
            "check_online_status": { "user_id": target, "viewer_id": imposter },
        })
        .to_string();
        let (reply, _) = dispatch(viewer, &frame, Some(&rig.check)).await;
        assert_eq!(reply["code"], "presence.not_permitted");
    }
}

//! The WebSocket upgrade route (`GET /v1/ws`) and the per-connection
//! read/write loop: authenticates via a query-string access token —
//! browsers cannot set an `Authorization` header on a WS handshake, so this
//! is the one place in the codebase a token travels outside that header —
//! registers the session with the local [`Registry`], and runs a heartbeat
//! alongside the incoming message stream until the client disconnects or
//! goes silent.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use actix_web::{web, HttpRequest, HttpResponse};
use actix_ws::{CloseCode, CloseReason, Message};
use futures_util::StreamExt;
use kudicall_app::calls::start_offline_contact_call::{
    StartOfflineContactCall, StartOfflineContactCallCommand,
};
use kudicall_app::messaging::acknowledge_delivery::AcknowledgeDelivery;
use kudicall_app::presence::check_online_status::CheckOnlineStatus;
use kudicall_app::presence::record_activity::RecordActivity;
use kudicall_domain::identity::AccessTokenVerifier;

use crate::error::ApiError;
use crate::openapi::tags;
use crate::ws::registry::Registry;
use crate::ws::{WsClientMessage, WsOutgoingMessage};

async fn dispatch_text(
    user_id: kudicall_common::UserId,
    text: &[u8],
    session: &mut actix_ws::Session,
    offline: Option<&Arc<StartOfflineContactCall>>,
    acknowledge: Option<&Arc<AcknowledgeDelivery>>,
    check_online: Option<&Arc<CheckOnlineStatus>>,
    last_heartbeat: &mut Instant,
) -> Result<(), actix_ws::Closed> {
    // The mobile client's `{"check_online_status": {...}}` has no `type` tag, so
    // it is recognised before the tagged parse. A valid lookup counts as
    // activity; a malformed one does not extend the deadline.
    if let Some(lookup) = crate::ws::presence::parse_bare(text) {
        if matches!(lookup, crate::ws::presence::Lookup::Target(_)) {
            *last_heartbeat = Instant::now();
        }
        let response =
            crate::ws::presence::handle_lookup(user_id, lookup, None, None, check_online).await;
        return session
            .text(serde_json::to_string(&response).unwrap_or_default())
            .await;
    }
    let response = match serde_json::from_slice::<WsClientMessage>(text) {
        Ok(WsClientMessage::Heartbeat {}) => {
            *last_heartbeat = Instant::now();
            WsOutgoingMessage::HeartbeatAck {}
        }
        Ok(WsClientMessage::Custom {
            event_type,
            client_message_id,
            payload,
        }) if event_type == crate::ws::presence::CHECK_ONLINE_STATUS => {
            let lookup = crate::ws::presence::parse_body(payload);
            if matches!(lookup, crate::ws::presence::Lookup::Target(_)) {
                *last_heartbeat = Instant::now();
            }
            crate::ws::presence::handle_lookup(
                user_id,
                lookup,
                Some(&event_type),
                client_message_id,
                check_online,
            )
            .await
        }
        Ok(WsClientMessage::Custom {
            event_type,
            client_message_id,
            payload,
        }) => {
            crate::ws::receipts::handle_custom(
                user_id,
                event_type,
                client_message_id,
                payload,
                acknowledge,
            )
            .await
        }
        Ok(WsClientMessage::StartCall { id_type, callee_id }) if id_type == "phone_number" => {
            let Some(uc) = offline else {
                return session
                    .text(
                        serde_json::to_string(&WsOutgoingMessage::command_error(
                            "internal_error",
                            "Call service is unavailable.",
                        ))
                        .unwrap_or_default(),
                    )
                    .await;
            };
            let Some(phone_number) = callee_id else {
                return session
                    .text(
                        serde_json::to_string(&WsOutgoingMessage::command_error(
                            "request.validation",
                            "callee_id is required.",
                        ))
                        .unwrap_or_default(),
                    )
                    .await;
            };
            match uc
                .execute(StartOfflineContactCallCommand {
                    caller_id: user_id,
                    phone_number,
                })
                .await
            {
                Ok(outcome) => WsOutgoingMessage::OfflineCallStarted {
                    call_id: outcome.call_id,
                    channel_id: outcome.channel_id,
                    status: "ringing".into(),
                    token: outcome.token,
                    server_url: outcome.server_url,
                },
                Err(error) => {
                    tracing::warn!(%user_id,%error,"offline-call command rejected");
                    WsOutgoingMessage::command_error(
                        "call.offline_rejected",
                        "The offline call could not be started.",
                    )
                }
            }
        }
        Ok(WsClientMessage::StartCall { .. }) => WsOutgoingMessage::command_error(
            "request.unsupported",
            "This StartCall target is not supported over WebSocket.",
        ),
        Err(_) => WsOutgoingMessage::command_error(
            "request.malformed",
            "The WebSocket message could not be parsed.",
        ),
    };
    session
        .text(serde_json::to_string(&response).unwrap_or_default())
        .await
}

/// A presence change for one connection.
enum PresenceEvent {
    Connect,
    Touch,
    Disconnect,
}

/// Tell presence about a connection event. A failure is logged and never
/// affects the socket: presence is best effort, and the next activity repairs
/// a missed write.
async fn record_presence(
    presence: Option<&Arc<RecordActivity>>,
    user_id: kudicall_common::UserId,
    connection_id: crate::ws::registry::ConnectionId,
    event: PresenceEvent,
) {
    let Some(presence) = presence else {
        return;
    };
    let result = match event {
        PresenceEvent::Connect => presence.connect(user_id, connection_id).await.map(|_| ()),
        PresenceEvent::Touch => presence.touch(user_id, connection_id).await,
        PresenceEvent::Disconnect => presence
            .disconnect(user_id, connection_id)
            .await
            .map(|_| ()),
    };
    if let Err(error) = result {
        tracing::warn!(%user_id, %error, "presence update failed");
    }
}

/// How often the server pings an idle connection, and how long it waits
/// for a pong before giving up on it — legacy's own production values
/// (owner-confirmed 2026-08-18 against the same Cloudflare WS idle-timeout
/// assumption this phase inherits).
const HEARTBEAT_INTERVAL: Duration = Duration::from_secs(30);
const CLIENT_TIMEOUT: Duration = Duration::from_secs(60);

/// Upgrade to a WebSocket connection for realtime push events.
///
/// A successful request switches protocols (101) instead of returning a body.
/// Auth is a `?token=` query parameter carrying the same access token every
/// REST route accepts as a bearer header, verified through the identical
/// `Arc<dyn AccessTokenVerifier>` port. The native browser `WebSocket` API
/// cannot set an `Authorization` header on the handshake, so this is the one
/// place the token travels outside it. The token is short-lived, the same
/// tradeoff already accepted elsewhere in this codebase for a secret appearing
/// in a URL. Other query parameters are ignored, and the verified token alone
/// decides the actor.
///
/// The token is checked once, at the handshake. Reconnect after a refresh to
/// use the new token; a connection that is already open stays open when its
/// token later expires.
///
/// Server to client: JSON text frames, each an object with a `type` field
/// naming the event (the `WsOutgoingMessage` schema). Delivery is best-effort
/// and at-most-once, with no event id and no replay after a reconnect. Many
/// events carry only ids, so refetch the resource on receipt.
///
/// Client to server: `StartCall` (`start_call`, `startCall`) with
/// `id_type: "phone_number"` and an E.164 `callee_id` calls an offline
/// contact. Registered-user calls and call state changes use the REST API
/// (`POST /v1/calls`). A malformed or unsupported command gets a
/// `CommandError` and the socket stays open. A JSON heartbeat, `{"type":
/// "heartbeat"}`, and protocol Ping/Pong frames refresh the 60-second idle
/// timeout; a JSON heartbeat is answered with `HeartbeatAck`. A
/// `check_online_status` lookup (`{"check_online_status": {"user_id": "…"}}`)
/// is answered with a `UserOnlineStatus` snapshot or a `CommandError`. Binary
/// frames are ignored.
#[utoipa::path(
    get,
    path = "/v1/ws",
    tag = tags::REALTIME,
    params(
        ("token" = String, Query, description = "Access token — the same one sent as a Bearer header on every other route. Required."),
    ),
    responses(
        (status = 101, description = "Switching Protocols — the WebSocket connection is established"),
        (status = 401, description = "Missing or invalid token", body = ApiError),
    ),
)]
pub async fn ws_route(
    req: HttpRequest,
    body: web::Payload,
    query: web::Query<HashMap<String, String>>,
    registry: web::Data<Registry>,
) -> Result<HttpResponse, ApiError> {
    let token = query.get("token").ok_or_else(ApiError::unauthenticated)?;

    let verifier = req
        .app_data::<web::Data<Arc<dyn AccessTokenVerifier>>>()
        .ok_or_else(ApiError::internal)?;
    let verified = verifier
        .verify(token)
        .map_err(|_| ApiError::unauthenticated())?;
    let user_id = verified.user_id;

    let (response, mut session, mut msg_stream) =
        actix_ws::handle(&req, body).map_err(|_| ApiError::internal())?;

    let registry = registry.into_inner();
    let offline = req
        .app_data::<web::Data<Arc<StartOfflineContactCall>>>()
        .map(|data| data.get_ref().clone());
    let acknowledge = req
        .app_data::<web::Data<Arc<AcknowledgeDelivery>>>()
        .map(|data| data.get_ref().clone());
    let check_online = req
        .app_data::<web::Data<Arc<CheckOnlineStatus>>>()
        .map(|data| data.get_ref().clone());
    let presence = req
        .app_data::<web::Data<Arc<RecordActivity>>>()
        .map(|data| data.get_ref().clone());
    let connection_id = registry.register(user_id, session.clone());
    record_presence(
        presence.as_ref(),
        user_id,
        connection_id,
        PresenceEvent::Connect,
    )
    .await;

    actix_web::rt::spawn(async move {
        let mut last_heartbeat = Instant::now();
        let mut interval = actix_web::rt::time::interval(HEARTBEAT_INTERVAL);

        loop {
            tokio::select! {
                _ = interval.tick() => {
                    if last_heartbeat.elapsed() > CLIENT_TIMEOUT {
                        tracing::info!(%user_id, "WS client heartbeat timeout, closing");
                        break;
                    }
                    if session.ping(b"").await.is_err() {
                        break;
                    }
                }
                msg = msg_stream.next() => {
                    match msg {
                        Some(Ok(Message::Ping(bytes))) => {
                            last_heartbeat = Instant::now();
                            record_presence(presence.as_ref(), user_id, connection_id, PresenceEvent::Touch).await;
                            if session.pong(&bytes).await.is_err() {
                                break;
                            }
                        }
                        Some(Ok(Message::Pong(_))) => {
                            last_heartbeat = Instant::now();
                            record_presence(presence.as_ref(), user_id, connection_id, PresenceEvent::Touch).await;
                        }
                        Some(Ok(Message::Text(text))) => {
                            let before = last_heartbeat;
                            if dispatch_text(user_id, text.as_ref(), &mut session, offline.as_ref(), acknowledge.as_ref(), check_online.as_ref(), &mut last_heartbeat).await.is_err() { break; }
                            // Only a frame that refreshed the idle deadline counts as
                            // activity, so garbage cannot keep a user looking online.
                            if last_heartbeat != before {
                                record_presence(presence.as_ref(), user_id, connection_id, PresenceEvent::Touch).await;
                            }
                        }
                        Some(Ok(Message::Close(_))) | None => break,
                        Some(Ok(_)) => {}
                        Some(Err(error)) => {
                            tracing::warn!(%user_id, %error, "WS protocol error");
                            break;
                        }
                    }
                }
            }
        }

        // A peer may already have closed; cleanup must still unregister it.
        if let Err(error) = session
            .close(Some(CloseReason::from(CloseCode::Normal)))
            .await
        {
            tracing::warn!(%user_id, %error, "WS session already closed during cleanup");
        }
        registry.unregister(user_id, connection_id);
        record_presence(
            presence.as_ref(),
            user_id,
            connection_id,
            PresenceEvent::Disconnect,
        )
        .await;
    });

    Ok(response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::{test, App};
    use kudicall_common::UserId;
    use kudicall_domain::error::DomainError;
    use kudicall_domain::identity::{AccessTokenVerifier, UserRole, VerifiedAccess};

    struct FakeVerifier;
    impl AccessTokenVerifier for FakeVerifier {
        fn verify(&self, token: &str) -> Result<VerifiedAccess, DomainError> {
            if token == "good" {
                Ok(VerifiedAccess {
                    user_id: UserId::generate(),
                    role: UserRole::Buyer,
                })
            } else {
                Err(DomainError::InvalidAccessToken)
            }
        }
    }

    fn verifier() -> web::Data<Arc<dyn AccessTokenVerifier>> {
        web::Data::new(Arc::new(FakeVerifier) as Arc<dyn AccessTokenVerifier>)
    }

    #[actix_web::test]
    async fn a_missing_token_is_401() {
        let app = test::init_service(
            App::new()
                .app_data(verifier())
                .app_data(web::Data::new(Registry::default()))
                .route("/ws", web::get().to(ws_route)),
        )
        .await;
        let req = test::TestRequest::get()
            .uri("/ws")
            .insert_header(("connection", "upgrade"))
            .insert_header(("upgrade", "websocket"))
            .insert_header(("sec-websocket-version", "13"))
            .insert_header(("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==")) // gitleaks:allow -- RFC 6455 §1.2 public example nonce, not a secret
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 401);
    }

    #[actix_web::test]
    async fn an_invalid_token_is_401() {
        let app = test::init_service(
            App::new()
                .app_data(verifier())
                .app_data(web::Data::new(Registry::default()))
                .route("/ws", web::get().to(ws_route)),
        )
        .await;
        let req = test::TestRequest::get()
            .uri("/ws?token=nope")
            .insert_header(("connection", "upgrade"))
            .insert_header(("upgrade", "websocket"))
            .insert_header(("sec-websocket-version", "13"))
            .insert_header(("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==")) // gitleaks:allow -- RFC 6455 §1.2 public example nonce, not a secret
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 401);
    }

    #[actix_web::test]
    async fn a_valid_token_upgrades_and_registers_the_session() {
        let registry = Arc::new(Registry::default());
        let app = test::init_service(
            App::new()
                .app_data(verifier())
                .app_data(web::Data::from(registry.clone()))
                .route("/ws", web::get().to(ws_route)),
        )
        .await;
        let req = test::TestRequest::get()
            .uri("/ws?token=good")
            .insert_header(("connection", "upgrade"))
            .insert_header(("upgrade", "websocket"))
            .insert_header(("sec-websocket-version", "13"))
            .insert_header(("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==")) // gitleaks:allow -- RFC 6455 §1.2 public example nonce, not a secret
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 101, "a valid handshake switches protocols");

        // The registration happens synchronously in the handler, before the
        // spawned read/write loop even starts — no timing race to wait out.
        assert_eq!(registry.all_sessions().len(), 1);
    }

    #[actix_web::test]
    async fn close_all_runs_against_a_registered_session_without_panicking() {
        let registry = Arc::new(Registry::default());
        let app = test::init_service(
            App::new()
                .app_data(verifier())
                .app_data(web::Data::from(registry.clone()))
                .route("/ws", web::get().to(ws_route)),
        )
        .await;
        let req = test::TestRequest::get()
            .uri("/ws?token=good")
            .insert_header(("connection", "upgrade"))
            .insert_header(("upgrade", "websocket"))
            .insert_header(("sec-websocket-version", "13"))
            .insert_header(("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==")) // gitleaks:allow -- RFC 6455 §1.2 public example nonce, not a secret
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 101);
        assert_eq!(registry.all_sessions().len(), 1);

        // The graceful-shutdown path this exercises — every registered
        // session gets a close frame, best-effort, and must never panic or
        // hang even against a session whose read/write loop the test
        // harness never actually drives.
        registry.close_all().await;
    }
}

#[cfg(test)]
#[path = "inbound_tests.rs"]
mod inbound_tests;

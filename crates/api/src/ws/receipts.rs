//! The `custom` / `message_delivered` WebSocket command: the recipient's
//! device confirms it stored messages. The acknowledging account is always
//! the socket's verified user, never anything in the frame.

use std::sync::Arc;

use kudicall_app::error::UseCaseError;
use kudicall_app::messaging::acknowledge_delivery::{
    AcknowledgeDelivery, AcknowledgeDeliveryCommand,
};
use kudicall_common::{ConversationId, MessageId, UserId};
use kudicall_domain::DomainError;
use serde::Deserialize;

use crate::ws::message::{CommandAckData, WsOutgoingMessage};

/// The only `custom` command this server handles.
const MESSAGE_DELIVERED: &str = "message_delivered";

/// Longest accepted `client_message_id`. It is echoed back, so it is bounded.
const MAX_CLIENT_MESSAGE_ID_LEN: usize = 128;

#[derive(Debug, Deserialize)]
struct DeliveredPayload {
    conversation_id: ConversationId,
    message_ids: Vec<MessageId>,
}

/// A refusal that echoes the command's correlation fields.
fn refuse(
    code: &str,
    message: &str,
    event_type: &str,
    client_message_id: Option<String>,
) -> WsOutgoingMessage {
    WsOutgoingMessage::CommandError {
        code: code.to_string(),
        message: message.to_string(),
        client_message_id,
        event_type: Some(event_type.to_string()),
    }
}

/// Handles one `custom` command and returns the single frame to send back.
///
/// `actor` is the socket's verified user. Nothing in the payload can name a
/// different acknowledging account.
pub(crate) async fn handle_custom(
    actor: UserId,
    event_type: String,
    client_message_id: Option<String>,
    payload: serde_json::Value,
    acknowledge: Option<&Arc<AcknowledgeDelivery>>,
) -> WsOutgoingMessage {
    if event_type != MESSAGE_DELIVERED {
        return refuse(
            "request.unsupported",
            "This custom command is not supported.",
            &event_type,
            client_message_id.filter(|id| id.len() <= MAX_CLIENT_MESSAGE_ID_LEN),
        );
    }
    if client_message_id
        .as_ref()
        .is_some_and(|id| id.len() > MAX_CLIENT_MESSAGE_ID_LEN)
    {
        return refuse(
            "request.validation",
            "client_message_id is too long.",
            &event_type,
            None,
        );
    }
    let Ok(payload) = serde_json::from_value::<DeliveredPayload>(payload) else {
        return refuse(
            "request.validation",
            "conversation_id and message_ids are required.",
            &event_type,
            client_message_id,
        );
    };
    let Some(acknowledge) = acknowledge else {
        return refuse(
            "internal_error",
            "Delivery acknowledgements are unavailable.",
            &event_type,
            client_message_id,
        );
    };

    match acknowledge
        .execute(AcknowledgeDeliveryCommand {
            actor_id: actor,
            conversation_id: payload.conversation_id,
            message_ids: payload.message_ids,
        })
        .await
    {
        Ok(receipt) => WsOutgoingMessage::CommandAck {
            data: CommandAckData {
                event_type,
                client_message_id,
                conversation_id: receipt.conversation_id,
                message_ids: receipt.accepted,
            },
        },
        Err(UseCaseError::InvalidReceiptBatch) => refuse(
            "request.validation",
            "message_ids must contain between 1 and 100 ids.",
            &event_type,
            client_message_id,
        ),
        Err(UseCaseError::Domain(DomainError::ReceiptRejected)) => refuse(
            "receipt.rejected",
            "The delivery acknowledgement was rejected.",
            &event_type,
            client_message_id,
        ),
        Err(error) => {
            // Safe ids only: no message bodies, no tokens.
            tracing::error!(%actor, %error, "delivery acknowledgement failed");
            refuse(
                "internal_error",
                "The delivery acknowledgement could not be recorded.",
                &event_type,
                client_message_id,
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use chrono::{DateTime, TimeZone, Utc};
    use kudicall_app::messaging::testing::{
        FakeConversationRepository, FakeRealtimePublisher, FakeReceiptRepository, SharedStore,
        Store,
    };
    use kudicall_common::Clock;
    use kudicall_domain::messaging::{Conversation, Message, MessageBody};
    use serde_json::json;

    use super::*;

    fn t0() -> DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    struct FixedClock;
    impl Clock for FixedClock {
        fn now(&self) -> DateTime<Utc> {
            t0()
        }
    }

    struct World {
        uc: Arc<AcknowledgeDelivery>,
        store: SharedStore,
        a: UserId,
        b: UserId,
        conversation: ConversationId,
    }

    fn world() -> World {
        let a = UserId::generate();
        let b = UserId::generate();
        let conversation = ConversationId::generate();
        let (c, participants) = Conversation::create_direct(conversation, a, b, t0()).unwrap();
        let store: SharedStore = Arc::new(Mutex::new(Store {
            conversations: vec![c],
            participants: participants.to_vec(),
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
        World {
            uc,
            store,
            a,
            b,
            conversation,
        }
    }

    fn send(w: &World, sender: UserId) -> MessageId {
        let message = Message::new(
            MessageId::generate(),
            w.conversation,
            sender,
            MessageBody::parse("hi").unwrap(),
            t0(),
        );
        let id = message.id;
        w.store.lock().unwrap().messages.push(message);
        id
    }

    fn payload(w: &World, ids: &[MessageId]) -> serde_json::Value {
        json!({ "conversation_id": w.conversation, "message_ids": ids })
    }

    async fn run(
        w: &World,
        actor: UserId,
        client_message_id: Option<&str>,
        payload: serde_json::Value,
    ) -> serde_json::Value {
        let frame = handle_custom(
            actor,
            "message_delivered".to_string(),
            client_message_id.map(str::to_string),
            payload,
            Some(&w.uc),
        )
        .await;
        serde_json::to_value(frame).unwrap()
    }

    #[tokio::test]
    async fn a_valid_ack_replies_with_a_command_ack_echoing_the_transport_id() {
        let w = world();
        let m1 = send(&w, w.a);

        let reply = run(&w, w.b, Some("mabc1234-x7p9q2rs"), payload(&w, &[m1])).await;

        assert_eq!(reply["type"], "CommandAck");
        assert_eq!(reply["data"]["event_type"], "message_delivered");
        assert_eq!(reply["data"]["client_message_id"], "mabc1234-x7p9q2rs");
        assert_eq!(reply["data"]["conversation_id"], json!(w.conversation));
        assert_eq!(reply["data"]["message_ids"], json!([m1]));
        assert_eq!(w.store.lock().unwrap().receipts.len(), 1);
    }

    #[tokio::test]
    async fn the_ack_omits_client_message_id_when_none_was_sent() {
        let w = world();
        let m1 = send(&w, w.a);

        let reply = run(&w, w.b, None, payload(&w, &[m1])).await;

        assert_eq!(reply["type"], "CommandAck");
        assert!(reply["data"].get("client_message_id").is_none());
    }

    #[tokio::test]
    async fn a_retry_under_a_different_transport_id_is_acked_again_with_one_receipt() {
        let w = world();
        let m1 = send(&w, w.a);
        run(&w, w.b, Some("first"), payload(&w, &[m1])).await;

        let reply = run(&w, w.b, Some("second"), payload(&w, &[m1])).await;

        assert_eq!(reply["type"], "CommandAck");
        assert_eq!(reply["data"]["client_message_id"], "second");
        assert_eq!(w.store.lock().unwrap().receipts.len(), 1);
    }

    #[tokio::test]
    async fn the_actor_is_the_socket_user_so_a_sender_cannot_ack_its_own_message() {
        let w = world();
        let mine = send(&w, w.a);

        let reply = run(&w, w.a, Some("t1"), payload(&w, &[mine])).await;

        assert_eq!(reply["type"], "CommandError");
        assert_eq!(reply["code"], "receipt.rejected");
        assert_eq!(reply["event_type"], "message_delivered");
        assert_eq!(reply["client_message_id"], "t1");
        assert!(w.store.lock().unwrap().receipts.is_empty());
    }

    #[tokio::test]
    async fn an_empty_or_oversized_batch_is_a_validation_error() {
        let w = world();
        let empty = run(&w, w.b, Some("t1"), payload(&w, &[])).await;
        assert_eq!(empty["code"], "request.validation");

        let ids: Vec<MessageId> = (0..101).map(|_| send(&w, w.a)).collect();
        let big = run(&w, w.b, Some("t2"), payload(&w, &ids)).await;
        assert_eq!(big["code"], "request.validation");
        assert_eq!(big["client_message_id"], "t2");
        assert!(w.store.lock().unwrap().receipts.is_empty());
    }

    #[tokio::test]
    async fn a_malformed_payload_is_a_validation_error() {
        let w = world();
        for bad in [
            json!({}),
            json!({"conversation_id": "not-a-uuid", "message_ids": []}),
            json!({"conversation_id": w.conversation, "message_ids": "nope"}),
            json!({"conversation_id": w.conversation, "message_ids": ["x"]}),
            json!(null),
        ] {
            let reply = run(&w, w.b, None, bad).await;
            assert_eq!(reply["type"], "CommandError");
            assert_eq!(reply["code"], "request.validation");
        }
    }

    #[tokio::test]
    async fn a_too_long_transport_id_is_a_validation_error() {
        let w = world();
        let m1 = send(&w, w.a);
        let long = "x".repeat(129);

        let reply = run(&w, w.b, Some(&long), payload(&w, &[m1])).await;

        assert_eq!(reply["code"], "request.validation");
        assert!(reply.get("client_message_id").is_none());
        assert!(w.store.lock().unwrap().receipts.is_empty());
    }

    #[tokio::test]
    async fn an_unknown_event_type_is_unsupported() {
        let w = world();
        let frame = handle_custom(
            w.b,
            "message_exploded".to_string(),
            Some("t1".to_string()),
            json!({}),
            Some(&w.uc),
        )
        .await;
        let reply = serde_json::to_value(frame).unwrap();
        assert_eq!(reply["code"], "request.unsupported");
        assert_eq!(reply["event_type"], "message_exploded");
    }

    #[tokio::test]
    async fn a_server_without_the_use_case_reports_an_internal_error() {
        let w = world();
        let m1 = send(&w, w.a);
        let frame = handle_custom(
            w.b,
            "message_delivered".to_string(),
            None,
            payload(&w, &[m1]),
            None,
        )
        .await;
        let reply = serde_json::to_value(frame).unwrap();
        assert_eq!(reply["code"], "internal_error");
    }
}

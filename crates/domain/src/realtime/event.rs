//! The [`RealtimeEvent`] enum: the closed set of things the WebSocket layer
//! can push to a connected user. Plain data — no behavior, no invariant to
//! protect, so fields are public and matched directly rather than hidden
//! behind accessors (contrast [`crate::wallet::port::OutboxMessage`], whose
//! private fields exist to keep it only constructible through `new`).
//!
//! Encoding to bytes happens in `infra`, never here — see
//! `artifacts/specs/2026-08-17-phase13-websocket-rewrite.md` §3.2 for why this
//! crate stays free of `serde`.

use chrono::{DateTime, Utc};
use kudicall_common::{
    CallId, CartId, ChatRequestId, ConversationId, InstantProductOfferId, InstantServiceOfferId,
    KeywordId, LedgerTransactionId, LocationSharingSessionId, MessageId, Money, OrderId, ServiceId,
    ServiceQuoteId, StoreId, UserId, VendorQueueAttemptId,
};
use uuid::Uuid;

use crate::calls::entity::CallType;
use crate::calls::value_object::{Questionnaire, TerminalReason, VendorQueueStatus};
use crate::commerce::value_object::OrderStatus;
use crate::messaging::value_object::GeoCoordinate;
use crate::presence::PresenceSnapshot;

/// One realtime event, addressed to a single user, delivered over the
/// WebSocket layer if they are currently connected (to any replica).
///
/// Best-effort: a missed event is not a correctness defect (the client
/// recovers on next poll/refresh) — see the spec §3.3 for why publishing is
/// never transactional.
#[derive(Debug, Clone, PartialEq)]
pub enum RealtimeEvent {
    /// An accepted call participant shared an ephemeral calculator display.
    CalculatorShared {
        /// Explicit signaling channel whose accepted participants receive this notice.
        channel_id: String,
        /// Authenticated sender, supplied by the server rather than the client.
        sender_user_id: UserId,
        /// Display text only; never evaluated by the server.
        expression: String,
        /// Client's display result; never interpreted as a financial amount.
        result: String,
    },
    /// A wallet balance changed. Mirrors legacy's `broadcast_balance_update`,
    /// with `Money` in place of legacy's forbidden `f64`.
    BalanceUpdated {
        /// The balance after the change.
        new_balance: Money,
        /// What kind of movement caused it, e.g. `"deposit"`, `"withdrawal"`,
        /// `"transfer"`, `"escrow_release"`.
        transaction_kind: String,
        /// The amount moved.
        amount: Money,
        /// The transaction this event reports.
        transaction_id: LedgerTransactionId,
    },
    /// A human-readable notification about a wallet transaction. Sent
    /// alongside `BalanceUpdated`, not instead of it — mirrors legacy's
    /// separate `broadcast_transaction_notification` call.
    TransactionNotification {
        /// What kind of movement this describes.
        transaction_kind: String,
        /// The amount moved.
        amount: Money,
        /// A display-safe description, e.g. `"Wallet funded with ₦1,000.00"`.
        description: String,
        /// The transaction this event reports.
        transaction_id: LedgerTransactionId,
    },
    /// An order's lifecycle state changed.
    OrderStatusUpdated {
        /// The order that changed.
        order_id: OrderId,
        /// Its new status.
        new_status: OrderStatus,
    },
    /// An order was placed and its escrow leg funded.
    EscrowCreated {
        /// The order this escrow backs.
        order_id: OrderId,
        /// The seller who will eventually receive it.
        seller_id: UserId,
        /// The amount held in escrow.
        amount: Money,
    },
    /// Escrow was released to the seller (delivery confirmed) or reversed to
    /// the buyer (order cancelled) — both are a balance change, distinguished
    /// by which user this event is addressed to.
    EscrowReleased {
        /// The order whose escrow was released.
        order_id: OrderId,
        /// The recipient's balance after release.
        new_balance: Money,
        /// The amount released.
        amount: Money,
    },
    /// A cart's contents changed. Carries no line-item detail — the client
    /// re-fetches cart state on receipt, matching several of legacy's own
    /// cart WS handlers, which already did the same thing server-side.
    CartUpdated {
        /// The cart that changed.
        cart_id: CartId,
    },
    /// A customer's store-specific cart projection changed. Refetch the
    /// authorized vendor projection; no buyer cart contents are disclosed.
    VendorCartUpdated {
        /// Store whose vendor projection changed.
        store_id: StoreId,
        /// Customer whose store-specific projection changed.
        customer_user_id: UserId,
    },
    /// A message was sent into a conversation this user participates in.
    MessageSent {
        /// The conversation the message belongs to.
        conversation_id: ConversationId,
        /// The message itself.
        message_id: MessageId,
        /// Who sent it.
        sender_id: UserId,
    },
    /// A participant advanced their durable read cursor.
    ReadStateAdvanced {
        /// Conversation whose cursor changed.
        conversation_id: ConversationId,
        /// Participant who read the message.
        user_id: UserId,
        /// Furthest message read.
        through_message_id: MessageId,
    },
    /// A recipient device acknowledged these messages. Addressed to their
    /// sender. Only emitted after the receipts are persisted.
    MessagesDelivered {
        /// Conversation containing the messages.
        conversation_id: ConversationId,
        /// Messages newly confirmed delivered; never empty.
        message_ids: Vec<MessageId>,
        /// The persisted delivery time shared by all listed messages.
        timestamp: chrono::DateTime<chrono::Utc>,
    },
    /// The recipient read these messages. Addressed to their sender. Only
    /// emitted after the receipts are persisted.
    MessagesRead {
        /// Conversation containing the messages.
        conversation_id: ConversationId,
        /// Messages newly confirmed read; never empty.
        message_ids: Vec<MessageId>,
        /// The account that read them.
        read_by: UserId,
        /// The persisted read time shared by all listed messages.
        timestamp: chrono::DateTime<chrono::Utc>,
    },
    /// A user's presence changed, as the addressed viewer may see it. The
    /// snapshot was built for this viewer, so a viewer who must not see the
    /// user's activity receives a hidden snapshot, never the real state.
    PresenceChanged {
        /// The user's presence for the addressed viewer.
        snapshot: PresenceSnapshot,
    },
    /// Ephemeral typing state changed.
    TypingChanged {
        /// Conversation receiving the signal.
        conversation_id: ConversationId,
        /// Typing participant.
        user_id: UserId,
        /// Whether the participant is currently typing.
        is_typing: bool,
    },
    /// A reaction was added idempotently.
    ReactionAdded {
        /// Reacted-to message.
        message_id: MessageId,
        /// Reacting participant.
        user_id: UserId,
        /// Stable reaction text.
        reaction: String,
    },
    /// A reaction was removed idempotently.
    ReactionRemoved {
        /// Reacted-to message.
        message_id: MessageId,
        /// Reacting participant.
        user_id: UserId,
        /// Stable reaction text.
        reaction: String,
    },
    /// A message body was replaced after revision retention.
    MessageEdited {
        /// Conversation containing the message.
        conversation_id: ConversationId,
        /// Edited message.
        message_id: MessageId,
        /// Commit time.
        edited_at: DateTime<Utc>,
    },
    /// A message became a retained tombstone.
    MessageDeleted {
        /// Conversation containing the message.
        conversation_id: ConversationId,
        /// Deleted message.
        message_id: MessageId,
        /// First deletion time.
        deleted_at: DateTime<Utc>,
    },
    /// A vendor submitted (or updated) a price quote addressed to this
    /// customer. The price notice itself also lands as a chat message (see
    /// `SubmitQuote`'s doc comment) — this event exists so a connected
    /// client can react without polling, same reasoning as `CartUpdated`.
    /// Carries no service/store display name — an `api`-layer enrichment,
    /// matching `IncomingCall`'s precedent.
    QuoteReceived {
        /// The quote submitted or updated.
        quote_id: ServiceQuoteId,
        /// The quoted service.
        service_id: ServiceId,
        /// The store offering it.
        store_id: StoreId,
        /// The proposed price.
        quoted_price: Money,
    },
    /// A call rang for this user — the initial dispatch signal for a direct,
    /// store-fanout, or bulk (category/keyword) call. Mirrors legacy's
    /// `WsOutgoingMessage::IncomingCall` minus its embedded caller display
    /// fields — those are an `api`-layer enrichment, not domain state
    /// (matches `EscrowCreated`'s existing precedent of carrying `seller_id`,
    /// not the seller's name).
    IncomingCall {
        /// The call ringing.
        call_id: CallId,
        /// The signaling channel to join once accepted.
        channel_id: String,
        /// Who is calling.
        caller_id: UserId,
        /// Audio or video.
        call_type: CallType,
    },
    /// A callee accepted. Delivered to the caller; `api` also uses it to
    /// dismiss any other still-`Ringing` siblings on a fan-out call.
    CallAccepted {
        /// The call that was accepted.
        call_id: CallId,
        /// The signaling channel.
        channel_id: String,
        /// Who accepted.
        accepted_by: UserId,
    },
    /// Every recipient on a channel has now declined. Mirrors
    /// `control::mark_declined`'s `all_declined` gate — not sent per-row,
    /// only once the whole call is over.
    CallDeclined {
        /// The signaling channel.
        channel_id: String,
        /// The last recipient to decline (the one who tipped it to
        /// `all_declined`).
        declined_by: UserId,
        /// Why, if given.
        reason: Option<String>,
    },
    /// A call ended — hang-up, timeout, or the losing side of an accept
    /// race.
    CallEnded {
        /// The signaling channel.
        channel_id: String,
        /// Who ended it. `None` for a system-driven termination (e.g. every
        /// candidate in a bulk queue exhausted).
        ended_by: Option<UserId>,
        /// A short machine-readable reason, when known (e.g.
        /// `"answered_elsewhere"`, `"all_declined"`).
        reason: Option<String>,
    },
    /// The dialed PSTN contact answered an offline-contact call.
    OfflineCallAnswered {
        /// Durable offline-call attempt identifier.
        call_id: CallId,
        /// LiveKit room/channel joined by the app caller.
        channel_id: String,
    },
    /// The pre-call questionnaire was updated mid-dispatch (bulk calls
    /// only). Carries no field detail — mirrors `CartUpdated`'s
    /// re-fetch-on-receipt shape.
    QuestionnaireUpdated {
        /// The signaling channel.
        channel_id: String,
    },
    /// A preview was activated and the first attempt started ringing.
    DispatchStarted {
        /// The client-facing batch id.
        batch_id: Uuid,
        /// The signaling channel.
        channel_id: String,
        /// How many candidates are queued.
        queue_size: u32,
        /// The session's revision at the time of this event.
        revision: u32,
    },
    /// One attempt's status changed. Poll-and-push: the client's REST
    /// fallback (`GetBatchState`) recovers this same information.
    CandidateUpdated {
        /// The client-facing batch id.
        batch_id: Uuid,
        /// The signaling channel.
        channel_id: String,
        /// Which attempt changed.
        attempt_id: VendorQueueAttemptId,
        /// The attempt's store.
        store_id: StoreId,
        /// The attempt's position in the queue.
        position: u32,
        /// The attempt's new status.
        status: VendorQueueStatus,
        /// When this attempt started ringing, if it did.
        ring_started_at: Option<DateTime<Utc>>,
        /// When this attempt's ring window expires, if currently ringing.
        ring_expires_at: Option<DateTime<Utc>>,
        /// The session's revision at the time of this event.
        revision: u32,
    },
    /// The currently-rung store's side of the call is ringing. Addressed to
    /// the store, not the customer — the customer side gets
    /// `CandidateUpdated`/`DispatchStarted`/`DispatchFailed`.
    IncomingRoutedCall {
        /// The client-facing batch id.
        batch_id: Uuid,
        /// The signaling channel.
        channel_id: String,
        /// The attempt now ringing.
        attempt_id: VendorQueueAttemptId,
        /// The store being rung.
        store_id: StoreId,
        /// Who is calling.
        caller_id: UserId,
        /// Audio or video.
        call_type: CallType,
        /// The confirmed pre-call questionnaire.
        questionnaire: Questionnaire,
    },
    /// One attempt was accepted and the session connected.
    DispatchAccepted {
        /// The client-facing batch id.
        batch_id: Uuid,
        /// The signaling channel.
        channel_id: String,
        /// The winning attempt.
        attempt_id: VendorQueueAttemptId,
        /// Who accepted.
        accepted_by: UserId,
        /// The session's revision at the time of this event.
        revision: u32,
    },
    /// The queue was exhausted without an acceptance, or the customer
    /// cancelled.
    DispatchFailed {
        /// The client-facing batch id.
        batch_id: Uuid,
        /// The signaling channel.
        channel_id: String,
        /// Why the session ended without connecting.
        reason: TerminalReason,
        /// How many candidates were tried before this outcome.
        tried_count: u32,
        /// The session's revision at the time of this event.
        revision: u32,
    },
    /// A location-sharing session started, addressed to the recipient.
    LocationSharingStarted {
        /// The session that started.
        session_id: LocationSharingSessionId,
        /// Who is sharing their location.
        sharer_id: UserId,
        /// The conversation this session is attached to, if any.
        conversation_id: Option<ConversationId>,
        /// When this session stops accepting updates, if it has a fixed
        /// duration.
        expires_at: Option<DateTime<Utc>>,
    },
    /// A new coordinate was posted to an active location-sharing session,
    /// addressed to the recipient.
    LocationUpdateReceived {
        /// The session this update belongs to.
        session_id: LocationSharingSessionId,
        /// Who posted it — always the session's sharer.
        sharer_id: UserId,
        /// Where they were.
        coordinate: GeoCoordinate,
        /// GPS accuracy in meters, if reported.
        accuracy: Option<f64>,
        /// Direction of travel in degrees (0-360), if reported.
        heading: Option<f64>,
        /// Speed of travel in meters per second, if reported.
        speed: Option<f64>,
        /// When this update was recorded.
        timestamp: DateTime<Utc>,
    },
    /// A location-sharing session ended (stopped by the sharer), addressed
    /// to the recipient.
    LocationSharingEnded {
        /// The session that ended.
        session_id: LocationSharingSessionId,
        /// Who was sharing their location.
        sharer_id: UserId,
    },
    /// An instant-product offer was sent into a conversation, addressed to
    /// the other participant(s).
    InstantProductOffered {
        /// The offer that was sent.
        offer_id: InstantProductOfferId,
        /// The conversation it was sent into.
        conversation_id: ConversationId,
        /// Who sent it.
        sender_id: UserId,
        /// The offered product's name.
        product_name: String,
        /// The offered price.
        price: Money,
        /// Past this instant, the offer can no longer be responded to.
        expires_at: DateTime<Utc>,
    },
    /// An instant-service offer was sent into a conversation, addressed to
    /// the other participant(s).
    InstantServiceOffered {
        /// The offer that was sent.
        offer_id: InstantServiceOfferId,
        /// The conversation it was sent into.
        conversation_id: ConversationId,
        /// Who sent it.
        sender_id: UserId,
        /// The offered service's name.
        service_name: String,
        /// The offered price.
        price: Money,
        /// Past this instant, the offer can no longer be responded to.
        expires_at: DateTime<Utc>,
    },
    /// A customer's chat request was broadcast to a candidate store,
    /// addressed to every member of that store's team.
    ChatRequestReceived {
        /// The request that was broadcast.
        request_id: ChatRequestId,
        /// The store this notification is for.
        store_id: StoreId,
        /// The keyword it matches, if keyword-based.
        keyword_id: Option<KeywordId>,
        /// The first message text.
        message_text: String,
        /// Past this instant, the request is dead if unaccepted.
        expires_at: DateTime<Utc>,
    },
    /// A vendor accepted the customer's chat request, addressed to the
    /// customer who started it.
    ChatRequestAccepted {
        /// The request that was accepted.
        request_id: ChatRequestId,
        /// The store that accepted.
        store_id: StoreId,
        /// The conversation now open between them.
        conversation_id: ConversationId,
    },
}

#[cfg(test)]
mod tests {
    use chrono::{TimeZone, Utc};
    use kudicall_common::{
        CallId, CartId, ConversationId, Currency, LedgerTransactionId, MessageId, Money, OrderId,
        StoreId, UserId, VendorQueueAttemptId,
    };
    use rust_decimal::dec;

    use super::RealtimeEvent;
    use crate::calls::entity::CallType;
    use crate::calls::value_object::{
        CallIntentType, FrequencyType, LocationType, Questionnaire, TerminalReason, UrgencyLevel,
        VendorQueueStatus,
    };
    use crate::commerce::value_object::OrderStatus;

    #[test]
    fn balance_updated_carries_money_not_a_raw_number() {
        let event = RealtimeEvent::BalanceUpdated {
            new_balance: Money::new(dec!(5000.00), Currency::Ngn).expect("valid money"),
            transaction_kind: "deposit".to_string(),
            amount: Money::new(dec!(1000.00), Currency::Ngn).expect("valid money"),
            transaction_id: LedgerTransactionId::generate(),
        };
        match event {
            RealtimeEvent::BalanceUpdated { new_balance, .. } => {
                assert_eq!(new_balance.amount(), dec!(5000.00));
            }
            _ => panic!("expected BalanceUpdated"),
        }
    }

    #[test]
    fn cart_updated_carries_the_cart_id() {
        let cart_id = CartId::generate();
        let event = RealtimeEvent::CartUpdated { cart_id };
        match event {
            RealtimeEvent::CartUpdated { cart_id: got } => assert_eq!(got, cart_id),
            _ => panic!("expected CartUpdated"),
        }
    }

    #[test]
    fn quote_received_carries_quote_service_store_and_price() {
        let quote_id = kudicall_common::ServiceQuoteId::generate();
        let service_id = kudicall_common::ServiceId::generate();
        let store_id = StoreId::generate();
        let quoted_price = Money::new(dec!(25000.00), Currency::Ngn).expect("valid money");
        let event = RealtimeEvent::QuoteReceived {
            quote_id,
            service_id,
            store_id,
            quoted_price,
        };
        match event {
            RealtimeEvent::QuoteReceived {
                quote_id: got_quote_id,
                service_id: got_service_id,
                store_id: got_store_id,
                quoted_price: got_quoted_price,
            } => {
                assert_eq!(got_quote_id, quote_id);
                assert_eq!(got_service_id, service_id);
                assert_eq!(got_store_id, store_id);
                assert_eq!(got_quoted_price.amount(), dec!(25000.00));
            }
            _ => panic!("expected QuoteReceived"),
        }
    }

    #[test]
    fn order_status_updated_carries_the_new_status() {
        let order_id = OrderId::generate();
        let event = RealtimeEvent::OrderStatusUpdated {
            order_id,
            new_status: OrderStatus::Completed,
        };
        match event {
            RealtimeEvent::OrderStatusUpdated {
                order_id: got,
                new_status,
            } => {
                assert_eq!(got, order_id);
                assert_eq!(new_status, OrderStatus::Completed);
            }
            _ => panic!("expected OrderStatusUpdated"),
        }
    }

    #[test]
    fn message_sent_carries_conversation_message_and_sender() {
        let conversation_id = ConversationId::generate();
        let message_id = MessageId::generate();
        let sender_id = UserId::generate();
        let event = RealtimeEvent::MessageSent {
            conversation_id,
            message_id,
            sender_id,
        };
        match event {
            RealtimeEvent::MessageSent {
                conversation_id: c,
                message_id: m,
                sender_id: s,
            } => {
                assert_eq!(c, conversation_id);
                assert_eq!(m, message_id);
                assert_eq!(s, sender_id);
            }
            _ => panic!("expected MessageSent"),
        }
    }

    #[test]
    fn incoming_call_carries_call_and_channel_and_caller_and_type() {
        let call_id = CallId::generate();
        let channel_id = "sig_123".to_string();
        let caller_id = UserId::generate();
        let call_type = CallType::Audio;
        let event = RealtimeEvent::IncomingCall {
            call_id,
            channel_id: channel_id.clone(),
            caller_id,
            call_type,
        };
        match event {
            RealtimeEvent::IncomingCall {
                call_id: got_call_id,
                channel_id: got_channel_id,
                caller_id: got_caller_id,
                call_type: got_call_type,
            } => {
                assert_eq!(got_call_id, call_id);
                assert_eq!(got_channel_id, channel_id);
                assert_eq!(got_caller_id, caller_id);
                assert_eq!(got_call_type, call_type);
            }
            _ => panic!("expected IncomingCall"),
        }
    }

    #[test]
    fn call_ended_carries_channel_and_ended_by_and_reason() {
        let channel_id = "sig_456".to_string();
        let ended_by = UserId::generate();
        let reason = Some("answered_elsewhere".to_string());
        let event = RealtimeEvent::CallEnded {
            channel_id: channel_id.clone(),
            ended_by: Some(ended_by),
            reason: reason.clone(),
        };
        match event {
            RealtimeEvent::CallEnded {
                channel_id: got_channel_id,
                ended_by: got_ended_by,
                reason: got_reason,
            } => {
                assert_eq!(got_channel_id, channel_id);
                assert_eq!(got_ended_by, Some(ended_by));
                assert_eq!(got_reason, reason);
            }
            _ => panic!("expected CallEnded"),
        }
    }

    #[test]
    fn two_incoming_call_events_with_identical_fields_are_equal() {
        let call_id = CallId::generate();
        let channel_id = "sig_789".to_string();
        let caller_id = UserId::generate();
        assert_eq!(
            RealtimeEvent::IncomingCall {
                call_id,
                channel_id: channel_id.clone(),
                caller_id,
                call_type: CallType::Audio,
            },
            RealtimeEvent::IncomingCall {
                call_id,
                channel_id,
                caller_id,
                call_type: CallType::Audio,
            }
        );
    }

    #[test]
    fn dispatch_started_carries_every_routing_field() {
        let batch_id = uuid::Uuid::new_v4();
        let channel_id = "routing-1".to_string();
        let event = RealtimeEvent::DispatchStarted {
            batch_id,
            channel_id: channel_id.clone(),
            queue_size: 4,
            revision: 2,
        };

        match event {
            RealtimeEvent::DispatchStarted {
                batch_id: got_batch_id,
                channel_id: got_channel_id,
                queue_size,
                revision,
            } => {
                assert_eq!(got_batch_id, batch_id);
                assert_eq!(got_channel_id, channel_id);
                assert_eq!(queue_size, 4);
                assert_eq!(revision, 2);
            }
            _ => panic!("expected DispatchStarted"),
        }
    }

    #[test]
    fn candidate_updated_carries_every_routing_field() {
        let batch_id = uuid::Uuid::new_v4();
        let channel_id = "routing-2".to_string();
        let attempt_id = VendorQueueAttemptId::generate();
        let store_id = StoreId::generate();
        let ring_started_at = Utc
            .with_ymd_and_hms(2026, 8, 31, 10, 0, 0)
            .single()
            .expect("valid timestamp");
        let ring_expires_at = Utc
            .with_ymd_and_hms(2026, 8, 31, 10, 0, 30)
            .single()
            .expect("valid timestamp");
        let event = RealtimeEvent::CandidateUpdated {
            batch_id,
            channel_id: channel_id.clone(),
            attempt_id,
            store_id,
            position: 3,
            status: VendorQueueStatus::Ringing,
            ring_started_at: Some(ring_started_at),
            ring_expires_at: Some(ring_expires_at),
            revision: 7,
        };

        match event {
            RealtimeEvent::CandidateUpdated {
                batch_id: got_batch_id,
                channel_id: got_channel_id,
                attempt_id: got_attempt_id,
                store_id: got_store_id,
                position,
                status,
                ring_started_at: got_ring_started_at,
                ring_expires_at: got_ring_expires_at,
                revision,
            } => {
                assert_eq!(got_batch_id, batch_id);
                assert_eq!(got_channel_id, channel_id);
                assert_eq!(got_attempt_id, attempt_id);
                assert_eq!(got_store_id, store_id);
                assert_eq!(position, 3);
                assert_eq!(status, VendorQueueStatus::Ringing);
                assert_eq!(got_ring_started_at, Some(ring_started_at));
                assert_eq!(got_ring_expires_at, Some(ring_expires_at));
                assert_eq!(revision, 7);
            }
            _ => panic!("expected CandidateUpdated"),
        }
    }

    #[test]
    fn incoming_routed_call_carries_every_routing_field() {
        let batch_id = uuid::Uuid::new_v4();
        let channel_id = "routing-3".to_string();
        let attempt_id = VendorQueueAttemptId::generate();
        let store_id = StoreId::generate();
        let caller_id = UserId::generate();
        let questionnaire = Questionnaire {
            intent_type: CallIntentType::ReadyToBuy,
            request_description: "A confirmed request description".to_string(),
            urgency_level: UrgencyLevel::VeryUrgent,
            is_one_time: true,
            location_type: Some(LocationType::Office),
            frequency_type: FrequencyType::Once,
            images: vec!["https://example.test/request.jpg".to_string()],
        };
        let event = RealtimeEvent::IncomingRoutedCall {
            batch_id,
            channel_id: channel_id.clone(),
            attempt_id,
            store_id,
            caller_id,
            call_type: CallType::Video,
            questionnaire: questionnaire.clone(),
        };

        match event {
            RealtimeEvent::IncomingRoutedCall {
                batch_id: got_batch_id,
                channel_id: got_channel_id,
                attempt_id: got_attempt_id,
                store_id: got_store_id,
                caller_id: got_caller_id,
                call_type,
                questionnaire: got_questionnaire,
            } => {
                assert_eq!(got_batch_id, batch_id);
                assert_eq!(got_channel_id, channel_id);
                assert_eq!(got_attempt_id, attempt_id);
                assert_eq!(got_store_id, store_id);
                assert_eq!(got_caller_id, caller_id);
                assert_eq!(call_type, CallType::Video);
                assert_eq!(got_questionnaire, questionnaire);
            }
            _ => panic!("expected IncomingRoutedCall"),
        }
    }

    #[test]
    fn dispatch_accepted_carries_every_routing_field() {
        let batch_id = uuid::Uuid::new_v4();
        let channel_id = "routing-4".to_string();
        let attempt_id = VendorQueueAttemptId::generate();
        let accepted_by = UserId::generate();
        let event = RealtimeEvent::DispatchAccepted {
            batch_id,
            channel_id: channel_id.clone(),
            attempt_id,
            accepted_by,
            revision: 9,
        };

        match event {
            RealtimeEvent::DispatchAccepted {
                batch_id: got_batch_id,
                channel_id: got_channel_id,
                attempt_id: got_attempt_id,
                accepted_by: got_accepted_by,
                revision,
            } => {
                assert_eq!(got_batch_id, batch_id);
                assert_eq!(got_channel_id, channel_id);
                assert_eq!(got_attempt_id, attempt_id);
                assert_eq!(got_accepted_by, accepted_by);
                assert_eq!(revision, 9);
            }
            _ => panic!("expected DispatchAccepted"),
        }
    }

    #[test]
    fn dispatch_failed_carries_every_routing_field() {
        let batch_id = uuid::Uuid::new_v4();
        let channel_id = "routing-5".to_string();
        let event = RealtimeEvent::DispatchFailed {
            batch_id,
            channel_id: channel_id.clone(),
            reason: TerminalReason::AllTimedOut,
            tried_count: 6,
            revision: 11,
        };

        match event {
            RealtimeEvent::DispatchFailed {
                batch_id: got_batch_id,
                channel_id: got_channel_id,
                reason,
                tried_count,
                revision,
            } => {
                assert_eq!(got_batch_id, batch_id);
                assert_eq!(got_channel_id, channel_id);
                assert_eq!(reason, TerminalReason::AllTimedOut);
                assert_eq!(tried_count, 6);
                assert_eq!(revision, 11);
            }
            _ => panic!("expected DispatchFailed"),
        }
    }
}

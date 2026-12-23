//! [`WsOutgoingMessage`]: the JSON envelope pushed to a connected client.
//! Converted by hand from `domain::realtime::RealtimeEvent` — like every
//! other DTO in this crate, a client never sees a domain type directly, and
//! money crosses as a decimal string, never a JSON number (CLAUDE.md §7.6).

use kudicall_common::{
    CallId, CartId, ChatRequestId, ConversationId, InstantProductOfferId, InstantServiceOfferId,
    KeywordId, LedgerTransactionId, LocationSharingSessionId, MessageId, Money, OrderId, ServiceId,
    ServiceQuoteId, StoreId, UserId, VendorQueueAttemptId,
};
use kudicall_domain::calls::Questionnaire;
use kudicall_domain::realtime::RealtimeEvent;
use serde::Deserialize;
use serde::Serialize;
use utoipa::ToSchema;

/// Typed client-to-server WebSocket messages.
#[derive(Debug, Deserialize, ToSchema)]
#[serde(tag = "type")]
pub enum WsClientMessage {
    /// Start a call. Phase 5 handles the offline-contact phone-number branch;
    /// registered-user calls continue through authenticated HTTP initiation.
    #[serde(alias = "start_call", alias = "startCall")]
    StartCall {
        /// Target kind; must be `phone_number` for this WS path.
        id_type: String,
        /// Target E.164 number.
        callee_id: Option<String>,
    },
    /// Refresh the connection timeout. The server replies `HeartbeatAck`.
    #[serde(rename = "heartbeat", alias = "Heartbeat")]
    Heartbeat {},
    /// A named custom command. Only `message_delivered` is handled: the
    /// recipient confirms its device stored the listed messages.
    #[serde(rename = "custom")]
    Custom {
        /// Command name, e.g. `message_delivered`.
        event_type: String,
        /// Opaque transport correlation id, echoed back in the reply. Not a
        /// message id and not necessarily a UUID.
        client_message_id: Option<String>,
        /// Command payload; its shape depends on `event_type`.
        #[schema(value_type = Object)]
        payload: serde_json::Value,
    },
}

/// Mirrors `crate::user::wallet::dto`'s own `render_amount` — duplicated
/// rather than shared, matching this crate's existing per-module convention
/// (`crate::user::commerce::dto` does the same).
fn render_amount(money: Money) -> String {
    let places = money.currency().minor_units().ilog10() as usize;
    format!("{:.*}", places, money.amount())
}

/// A confirmed pre-call questionnaire encoded for the WebSocket wire format.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct WsQuestionnaire {
    /// What the caller intends to do.
    pub intent_type: String,
    /// The caller's description of their request.
    pub request_description: String,
    /// How urgently the caller needs a response.
    pub urgency_level: String,
    /// Whether this is a one-time request.
    pub is_one_time: bool,
    /// Where the request applies, when specified.
    pub location_type: Option<String>,
    /// How frequently the caller needs the service.
    pub frequency_type: String,
    /// Supporting image URLs supplied by the caller.
    pub images: Vec<String>,
}

impl From<Questionnaire> for WsQuestionnaire {
    fn from(questionnaire: Questionnaire) -> Self {
        Self {
            intent_type: questionnaire.intent_type.as_str().to_string(),
            request_description: questionnaire.request_description,
            urgency_level: questionnaire.urgency_level.as_str().to_string(),
            is_one_time: questionnaire.is_one_time,
            location_type: questionnaire
                .location_type
                .map(|location| location.as_str().to_string()),
            frequency_type: questionnaire.frequency_type.as_str().to_string(),
            images: questionnaire.images,
        }
    }
}

/// Payload of [`WsOutgoingMessage::CommandAck`].
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CommandAckData {
    /// The command that was acknowledged, e.g. `message_delivered`.
    #[schema(example = "message_delivered")]
    pub event_type: String,
    /// Echo of the command's `client_message_id`, if it sent one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub client_message_id: Option<String>,
    /// Conversation the ids belong to.
    #[schema(value_type = String)]
    pub conversation_id: ConversationId,
    /// Every distinct message id now recorded as delivered, including ones
    /// acknowledged earlier. A client may stop retrying exactly these.
    #[schema(value_type = Vec<String>)]
    pub message_ids: Vec<MessageId>,
}

impl WsOutgoingMessage {
    /// A [`WsOutgoingMessage::CommandError`] with no correlation fields.
    pub fn command_error(code: &str, message: &str) -> Self {
        Self::CommandError {
            code: code.to_string(),
            message: message.to_string(),
            client_message_id: None,
            event_type: None,
        }
    }
}

/// Payload of [`WsOutgoingMessage::UserOnlineStatus`].
///
/// All four keys are always present. When `visibility` is `hidden` both
/// `is_online` and `last_seen_at` are explicit `null`s, which a client must not
/// show as offline.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct UserOnlineStatusData {
    /// The user the status is about.
    #[schema(value_type = String)]
    pub user_id: UserId,
    /// `true` while at least one of the user's devices is connected. `null`
    /// when `visibility` is `hidden`.
    #[schema(example = false)]
    pub is_online: Option<bool>,
    /// The server's last observed activity for the user (UTC, millis), or
    /// `null` when there is none or `visibility` is `hidden`.
    #[schema(example = "2026-10-02T08:55:30.000Z")]
    pub last_seen_at: Option<String>,
    /// `visible`, or `hidden` when the viewer may not see the user's activity.
    #[schema(example = "visible")]
    pub visibility: String,
}

impl From<&kudicall_domain::presence::PresenceSnapshot> for UserOnlineStatusData {
    fn from(snapshot: &kudicall_domain::presence::PresenceSnapshot) -> Self {
        Self {
            user_id: snapshot.user_id(),
            is_online: snapshot.is_online(),
            last_seen_at: snapshot.last_seen_at().map(render_timestamp),
            visibility: snapshot.visibility().as_str().to_string(),
        }
    }
}

/// Payload of [`WsOutgoingMessage::MessagesDelivered`].
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct MessagesDeliveredData {
    /// Conversation containing the messages.
    #[schema(value_type = String)]
    pub conversation_id: ConversationId,
    /// Messages newly confirmed delivered. Never empty.
    #[schema(value_type = Vec<String>)]
    pub message_ids: Vec<MessageId>,
    /// Persisted delivery time shared by all listed messages (UTC, millis).
    #[schema(example = "2026-10-02T09:00:02.000Z")]
    pub timestamp: String,
}

/// Payload of [`WsOutgoingMessage::MessagesRead`].
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct MessagesReadData {
    /// Conversation containing the messages.
    #[schema(value_type = String)]
    pub conversation_id: ConversationId,
    /// Messages newly confirmed read. Never empty.
    #[schema(value_type = Vec<String>)]
    pub message_ids: Vec<MessageId>,
    /// The account that read them.
    #[schema(value_type = String)]
    pub read_by: UserId,
    /// Persisted read time shared by all listed messages (UTC, millis).
    #[schema(example = "2026-10-02T09:00:10.000Z")]
    pub timestamp: String,
}

/// Wire form of a persisted instant: UTC with millisecond precision.
fn render_timestamp(at: chrono::DateTime<chrono::Utc>) -> String {
    at.to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// One realtime event, encoded for the wire. `type` tags the variant so a
/// client can dispatch on it without inspecting field shape.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(tag = "type")]
pub enum WsOutgoingMessage {
    /// Offline-contact PSTN dial-out began and the app may join the room.
    OfflineCallStarted {
        /// Durable attempt identifier.
        #[schema(value_type = String)]
        call_id: CallId,
        /// LiveKit room/channel.
        channel_id: String,
        /// Current lifecycle state (`ringing`).
        status: String,
        /// Caller room token.
        token: String,
        /// LiveKit client endpoint.
        server_url: String,
    },
    /// A client WS command was rejected.
    CommandError {
        /// Stable client-switchable code.
        code: String,
        /// Display-safe explanation.
        message: String,
        /// The `client_message_id` of the refused command, when it had a valid
        /// one. Lets a client match the refusal to the command.
        #[serde(skip_serializing_if = "Option::is_none")]
        client_message_id: Option<String>,
        /// The `event_type` of the refused `custom` command, when known.
        #[serde(skip_serializing_if = "Option::is_none")]
        event_type: Option<String>,
    },
    /// The reply to a JSON `heartbeat`. Proves the connection is alive in both
    /// directions, so a client's liveness probe can wait for it.
    HeartbeatAck {},
    /// A user's online state and last seen, as the viewer on this socket may
    /// see it. The reply to `check_online_status`, always sent for a permitted
    /// lookup, including when the user is offline. Also pushed unprompted when
    /// a user you have looked up comes online or goes offline.
    UserOnlineStatus {
        /// The status.
        data: UserOnlineStatusData,
    },
    /// A `custom` command committed. For `message_delivered` this is the
    /// recipient's proof that the receipts are stored, so it can stop retrying.
    CommandAck {
        /// What was acknowledged.
        data: CommandAckData,
    },
    /// A wallet balance changed.
    BalanceUpdated {
        /// The balance after the change.
        new_balance: String,
        /// What kind of movement caused it.
        transaction_kind: String,
        /// The amount moved.
        amount: String,
        /// The transaction this event reports.
        #[schema(value_type = String)]
        transaction_id: LedgerTransactionId,
    },
    /// A human-readable notification about a wallet transaction.
    TransactionNotification {
        /// What kind of movement this describes.
        transaction_kind: String,
        /// The amount moved.
        amount: String,
        /// A display-safe description.
        description: String,
        /// The transaction this event reports.
        #[schema(value_type = String)]
        transaction_id: LedgerTransactionId,
    },
    /// An order's lifecycle state changed.
    OrderStatusUpdated {
        /// The order that changed.
        #[schema(value_type = String)]
        order_id: OrderId,
        /// Its new status — the same stable text form the `status` column
        /// stores (`"placed"`/`"completed"`/`"cancelled"`).
        new_status: String,
    },
    /// An order was placed and its escrow leg funded.
    EscrowCreated {
        /// The order this escrow backs.
        #[schema(value_type = String)]
        order_id: OrderId,
        /// The seller who will eventually receive it.
        #[schema(value_type = String)]
        seller_id: UserId,
        /// The amount held in escrow.
        amount: String,
    },
    /// Escrow was released — to the seller (delivery confirmed) or reversed
    /// to the buyer (order cancelled), distinguished by which user this
    /// message is addressed to, not by a field on it.
    EscrowReleased {
        /// The order whose escrow was released.
        #[schema(value_type = String)]
        order_id: OrderId,
        /// The recipient's balance after release.
        new_balance: String,
        /// The amount released.
        amount: String,
    },
    /// A cart's contents changed. Carries no line-item detail — refetch on
    /// receipt.
    CartUpdated {
        /// The cart that changed.
        #[schema(value_type = String)]
        cart_id: CartId,
    },
    /// A customer's store-specific cart projection changed. Refetch the
    /// authorized vendor projection; no buyer cart contents are disclosed.
    VendorCartUpdated {
        /// Store whose vendor projection changed.
        #[schema(value_type = String)]
        store_id: StoreId,
        /// Customer whose store-specific projection changed.
        #[schema(value_type = String)]
        customer_user_id: UserId,
    },
    /// A message was sent into a conversation this user participates in.
    /// Carries no message body — refetch on receipt, same reasoning as
    /// `CartUpdated`.
    MessageSent {
        /// The conversation the message belongs to.
        #[schema(value_type = String)]
        conversation_id: ConversationId,
        /// The message itself.
        #[schema(value_type = String)]
        message_id: MessageId,
        /// Who sent it.
        #[schema(value_type = String)]
        sender_id: UserId,
    },
    /// A participant advanced their durable read cursor.
    ReadStateAdvanced {
        /// The conversation whose cursor moved.
        #[schema(value_type = String)]
        conversation_id: ConversationId,
        /// The participant who read.
        #[schema(value_type = String)]
        user_id: UserId,
        /// Everything up to and including this message is read.
        #[schema(value_type = String)]
        through_message_id: MessageId,
    },
    /// A recipient device acknowledged messages the user sent. Sent only after
    /// the receipts are persisted; REST history carries the same facts.
    MessagesDelivered {
        /// The delivery details.
        data: MessagesDeliveredData,
    },
    /// The recipient read messages the user sent. Sent only after the receipts
    /// are persisted; REST history carries the same facts.
    MessagesRead {
        /// The read details.
        data: MessagesReadData,
    },
    /// A participant started or stopped typing.
    TypingChanged {
        /// The conversation.
        #[schema(value_type = String)]
        conversation_id: ConversationId,
        /// Who started or stopped typing.
        #[schema(value_type = String)]
        user_id: UserId,
        /// `true` when typing started, `false` when it stopped.
        is_typing: bool,
    },
    /// A reaction was added.
    ReactionAdded {
        /// The message reacted to.
        #[schema(value_type = String)]
        message_id: MessageId,
        /// Who added the reaction.
        #[schema(value_type = String)]
        user_id: UserId,
        /// The reaction, e.g. an emoji.
        reaction: String,
    },
    /// A reaction was removed.
    ReactionRemoved {
        /// The message reacted to.
        #[schema(value_type = String)]
        message_id: MessageId,
        /// Who removed the reaction.
        #[schema(value_type = String)]
        user_id: UserId,
        /// The reaction, e.g. an emoji.
        reaction: String,
    },
    /// A message body changed after revision retention.
    MessageEdited {
        /// The conversation.
        #[schema(value_type = String)]
        conversation_id: ConversationId,
        /// The edited message. Refetch it for the new body.
        #[schema(value_type = String)]
        message_id: MessageId,
        /// When it was edited, as RFC 3339.
        edited_at: String,
    },
    /// A message became a tombstone.
    MessageDeleted {
        /// The conversation.
        #[schema(value_type = String)]
        conversation_id: ConversationId,
        /// The deleted message, now a tombstone.
        #[schema(value_type = String)]
        message_id: MessageId,
        /// When it was deleted, as RFC 3339.
        deleted_at: String,
    },
    /// A vendor submitted (or updated) a price quote addressed to this
    /// customer.
    QuoteReceived {
        /// The quote submitted or updated.
        #[schema(value_type = String)]
        quote_id: ServiceQuoteId,
        /// The quoted service.
        #[schema(value_type = String)]
        service_id: ServiceId,
        /// The store offering it.
        #[schema(value_type = String)]
        store_id: StoreId,
        /// The proposed price, rendered as a decimal string (CLAUDE.md §7.6).
        quoted_price: String,
    },
    /// A call rang for this user. Field-for-field pass-through of the
    /// domain event, added only to keep this match exhaustive ahead of D1
    /// (Phase 14 sub-step D1), which owns the real call WS DTO shape —
    /// e.g. caller display-name enrichment, matching legacy's
    /// `WsOutgoingMessage::IncomingCall`.
    IncomingCall {
        /// The call ringing.
        #[schema(value_type = String)]
        call_id: CallId,
        /// The signaling channel to join once accepted.
        channel_id: String,
        /// Who is calling.
        #[schema(value_type = String)]
        caller_id: UserId,
        /// `"audio"` or `"video"`.
        call_type: String,
    },
    /// A callee accepted this call.
    CallAccepted {
        /// The call that was accepted.
        #[schema(value_type = String)]
        call_id: CallId,
        /// The signaling channel.
        channel_id: String,
        /// Who accepted.
        #[schema(value_type = String)]
        accepted_by: UserId,
    },
    /// Every recipient on a channel declined.
    CallDeclined {
        /// The signaling channel.
        channel_id: String,
        /// The last recipient to decline.
        #[schema(value_type = String)]
        declined_by: UserId,
        /// Why, if given.
        reason: Option<String>,
    },
    /// A call ended.
    CallEnded {
        /// The signaling channel.
        channel_id: String,
        /// Who ended it, or `None` for a system-driven termination.
        #[schema(value_type = Option<String>)]
        ended_by: Option<UserId>,
        /// A short machine-readable reason, when known.
        reason: Option<String>,
    },
    /// A PSTN contact answered an offline-contact call.
    OfflineCallAnswered {
        /// Durable attempt identifier.
        #[schema(value_type = String)]
        call_id: CallId,
        /// LiveKit room/channel.
        channel_id: String,
    },
    /// A participant of an accepted call shared a calculation. Ephemeral:
    /// display it, do not store it.
    CalculatorShared {
        /// The signaling channel of the call.
        channel_id: String,
        /// The participant who shared it.
        #[schema(value_type = String)]
        sender_user_id: UserId,
        /// The expression as typed, e.g. `2500 * 3`.
        expression: String,
        /// The computed result, as text.
        result: String,
    },
    /// The pre-call questionnaire was updated mid-dispatch. Refetch it.
    QuestionnaireUpdated {
        /// The signaling channel.
        channel_id: String,
    },
    /// A routing preview was activated and its first candidate started ringing.
    DispatchStarted {
        /// The client-facing routing batch id.
        #[schema(value_type = String)]
        batch_id: uuid::Uuid,
        /// The signaling channel.
        channel_id: String,
        /// How many candidates are queued.
        queue_size: u32,
        /// The routing session revision represented by this event.
        revision: u32,
    },
    /// One routing candidate's status changed.
    CandidateUpdated {
        /// The client-facing routing batch id.
        #[schema(value_type = String)]
        batch_id: uuid::Uuid,
        /// The signaling channel.
        channel_id: String,
        /// The attempt that changed.
        #[schema(value_type = String)]
        attempt_id: VendorQueueAttemptId,
        /// The candidate store.
        #[schema(value_type = String)]
        store_id: StoreId,
        /// The candidate's position in the queue.
        position: u32,
        /// The candidate's stable status text.
        status: String,
        /// When ringing started, as RFC 3339, when applicable.
        ring_started_at: Option<String>,
        /// When the ring window expires, as RFC 3339, when applicable.
        ring_expires_at: Option<String>,
        /// The routing session revision represented by this event.
        revision: u32,
    },
    /// A routed call is ringing at the current candidate store.
    IncomingRoutedCall {
        /// The client-facing routing batch id.
        #[schema(value_type = String)]
        batch_id: uuid::Uuid,
        /// The signaling channel.
        channel_id: String,
        /// The attempt now ringing.
        #[schema(value_type = String)]
        attempt_id: VendorQueueAttemptId,
        /// The store being rung.
        #[schema(value_type = String)]
        store_id: StoreId,
        /// Who is calling.
        #[schema(value_type = String)]
        caller_id: UserId,
        /// `"audio"` or `"video"`.
        call_type: String,
        /// The confirmed pre-call questionnaire.
        questionnaire: WsQuestionnaire,
    },
    /// A routing candidate accepted and the session connected.
    DispatchAccepted {
        /// The client-facing routing batch id.
        #[schema(value_type = String)]
        batch_id: uuid::Uuid,
        /// The signaling channel.
        channel_id: String,
        /// The winning attempt.
        #[schema(value_type = String)]
        attempt_id: VendorQueueAttemptId,
        /// Who accepted.
        #[schema(value_type = String)]
        accepted_by: UserId,
        /// The routing session revision represented by this event.
        revision: u32,
    },
    /// Routing ended without a candidate accepting.
    DispatchFailed {
        /// The client-facing routing batch id.
        #[schema(value_type = String)]
        batch_id: uuid::Uuid,
        /// The signaling channel.
        channel_id: String,
        /// The stable terminal-reason text.
        reason: String,
        /// How many candidates were tried.
        tried_count: u32,
        /// The routing session revision represented by this event.
        revision: u32,
    },
    /// A location-sharing session started, addressed to the recipient.
    LocationSharingStarted {
        /// The session that started.
        #[schema(value_type = String)]
        session_id: LocationSharingSessionId,
        /// Who is sharing their location.
        #[schema(value_type = String)]
        sharer_id: UserId,
        /// The conversation this session is attached to, if any.
        #[schema(value_type = Option<String>)]
        conversation_id: Option<ConversationId>,
        /// When this session stops accepting updates, as RFC 3339, if it
        /// has a fixed duration.
        expires_at: Option<String>,
    },
    /// A new coordinate was posted to an active location-sharing session,
    /// addressed to the recipient.
    LocationUpdateReceived {
        /// The session this update belongs to.
        #[schema(value_type = String)]
        session_id: LocationSharingSessionId,
        /// Who posted it — always the session's sharer.
        #[schema(value_type = String)]
        sharer_id: UserId,
        /// Where they were.
        latitude: f64,
        /// Where they were.
        longitude: f64,
        /// GPS accuracy in meters, if reported.
        accuracy: Option<f64>,
        /// Direction of travel in degrees (0-360), if reported.
        heading: Option<f64>,
        /// Speed of travel in meters per second, if reported.
        speed: Option<f64>,
        /// When this update was recorded, as RFC 3339.
        timestamp: String,
    },
    /// A location-sharing session ended, addressed to the recipient.
    LocationSharingEnded {
        /// The session that ended.
        #[schema(value_type = String)]
        session_id: LocationSharingSessionId,
        /// Who was sharing their location.
        #[schema(value_type = String)]
        sharer_id: UserId,
    },
    /// A one-off product offer was sent into a chat conversation, addressed
    /// to the other participant(s).
    InstantProductOffered {
        /// The offer that was sent.
        #[schema(value_type = String)]
        offer_id: InstantProductOfferId,
        /// The conversation it was sent into.
        #[schema(value_type = String)]
        conversation_id: ConversationId,
        /// The team member who sent it.
        #[schema(value_type = String)]
        sender_id: UserId,
        /// The offered product's name.
        product_name: String,
        /// The offered price, as a decimal string.
        price: String,
        /// When it can no longer be responded to, as RFC 3339.
        expires_at: String,
    },
    /// A one-off service offer was sent into a chat conversation, addressed
    /// to the other participant(s).
    InstantServiceOffered {
        /// The offer that was sent.
        #[schema(value_type = String)]
        offer_id: InstantServiceOfferId,
        /// The conversation it was sent into.
        #[schema(value_type = String)]
        conversation_id: ConversationId,
        /// The team member who sent it.
        #[schema(value_type = String)]
        sender_id: UserId,
        /// The offered service's name.
        service_name: String,
        /// The offered price, as a decimal string.
        price: String,
        /// When it can no longer be responded to, as RFC 3339.
        expires_at: String,
    },
    /// A customer's chat request was broadcast to a candidate store,
    /// addressed to every member of that store's team.
    ChatRequestReceived {
        /// The request that was broadcast.
        #[schema(value_type = String)]
        request_id: ChatRequestId,
        /// The store this notification is for.
        #[schema(value_type = String)]
        store_id: StoreId,
        /// The keyword it matches, if keyword-based.
        #[schema(value_type = Option<String>)]
        keyword_id: Option<KeywordId>,
        /// The first message text.
        message_text: String,
        /// When the request is dead if unaccepted, as RFC 3339.
        expires_at: String,
    },
    /// A vendor accepted the customer's chat request, addressed to the
    /// customer who started it.
    ChatRequestAccepted {
        /// The request that was accepted.
        #[schema(value_type = String)]
        request_id: ChatRequestId,
        /// The store that accepted.
        #[schema(value_type = String)]
        store_id: StoreId,
        /// The conversation now open between them.
        #[schema(value_type = String)]
        conversation_id: ConversationId,
    },
}

impl From<RealtimeEvent> for WsOutgoingMessage {
    fn from(event: RealtimeEvent) -> Self {
        match event {
            RealtimeEvent::BalanceUpdated {
                new_balance,
                transaction_kind,
                amount,
                transaction_id,
            } => Self::BalanceUpdated {
                new_balance: render_amount(new_balance),
                transaction_kind,
                amount: render_amount(amount),
                transaction_id,
            },
            RealtimeEvent::TransactionNotification {
                transaction_kind,
                amount,
                description,
                transaction_id,
            } => Self::TransactionNotification {
                transaction_kind,
                amount: render_amount(amount),
                description,
                transaction_id,
            },
            RealtimeEvent::OrderStatusUpdated {
                order_id,
                new_status,
            } => Self::OrderStatusUpdated {
                order_id,
                new_status: new_status.as_str().to_string(),
            },
            RealtimeEvent::EscrowCreated {
                order_id,
                seller_id,
                amount,
            } => Self::EscrowCreated {
                order_id,
                seller_id,
                amount: render_amount(amount),
            },
            RealtimeEvent::EscrowReleased {
                order_id,
                new_balance,
                amount,
            } => Self::EscrowReleased {
                order_id,
                new_balance: render_amount(new_balance),
                amount: render_amount(amount),
            },
            RealtimeEvent::CartUpdated { cart_id } => Self::CartUpdated { cart_id },
            RealtimeEvent::VendorCartUpdated {
                store_id,
                customer_user_id,
            } => Self::VendorCartUpdated {
                store_id,
                customer_user_id,
            },
            RealtimeEvent::MessageSent {
                conversation_id,
                message_id,
                sender_id,
            } => Self::MessageSent {
                conversation_id,
                message_id,
                sender_id,
            },
            RealtimeEvent::ReadStateAdvanced {
                conversation_id,
                user_id,
                through_message_id,
            } => Self::ReadStateAdvanced {
                conversation_id,
                user_id,
                through_message_id,
            },
            // The same frame a `check_online_status` reply uses, so a client
            // handles a lookup answer and a pushed change identically.
            RealtimeEvent::PresenceChanged { snapshot } => Self::UserOnlineStatus {
                data: UserOnlineStatusData::from(&snapshot),
            },
            RealtimeEvent::MessagesDelivered {
                conversation_id,
                message_ids,
                timestamp,
            } => Self::MessagesDelivered {
                data: MessagesDeliveredData {
                    conversation_id,
                    message_ids,
                    timestamp: render_timestamp(timestamp),
                },
            },
            RealtimeEvent::MessagesRead {
                conversation_id,
                message_ids,
                read_by,
                timestamp,
            } => Self::MessagesRead {
                data: MessagesReadData {
                    conversation_id,
                    message_ids,
                    read_by,
                    timestamp: render_timestamp(timestamp),
                },
            },
            RealtimeEvent::TypingChanged {
                conversation_id,
                user_id,
                is_typing,
            } => Self::TypingChanged {
                conversation_id,
                user_id,
                is_typing,
            },
            RealtimeEvent::ReactionAdded {
                message_id,
                user_id,
                reaction,
            } => Self::ReactionAdded {
                message_id,
                user_id,
                reaction,
            },
            RealtimeEvent::ReactionRemoved {
                message_id,
                user_id,
                reaction,
            } => Self::ReactionRemoved {
                message_id,
                user_id,
                reaction,
            },
            RealtimeEvent::MessageEdited {
                conversation_id,
                message_id,
                edited_at,
            } => Self::MessageEdited {
                conversation_id,
                message_id,
                edited_at: edited_at.to_rfc3339(),
            },
            RealtimeEvent::MessageDeleted {
                conversation_id,
                message_id,
                deleted_at,
            } => Self::MessageDeleted {
                conversation_id,
                message_id,
                deleted_at: deleted_at.to_rfc3339(),
            },
            RealtimeEvent::QuoteReceived {
                quote_id,
                service_id,
                store_id,
                quoted_price,
            } => Self::QuoteReceived {
                quote_id,
                service_id,
                store_id,
                quoted_price: render_amount(quoted_price),
            },
            RealtimeEvent::IncomingCall {
                call_id,
                channel_id,
                caller_id,
                call_type,
            } => Self::IncomingCall {
                call_id,
                channel_id,
                caller_id,
                call_type: call_type.as_str().to_string(),
            },
            RealtimeEvent::CallAccepted {
                call_id,
                channel_id,
                accepted_by,
            } => Self::CallAccepted {
                call_id,
                channel_id,
                accepted_by,
            },
            RealtimeEvent::CallDeclined {
                channel_id,
                declined_by,
                reason,
            } => Self::CallDeclined {
                channel_id,
                declined_by,
                reason,
            },
            RealtimeEvent::CallEnded {
                channel_id,
                ended_by,
                reason,
            } => Self::CallEnded {
                channel_id,
                ended_by,
                reason,
            },
            RealtimeEvent::OfflineCallAnswered {
                call_id,
                channel_id,
            } => Self::OfflineCallAnswered {
                call_id,
                channel_id,
            },
            RealtimeEvent::CalculatorShared {
                channel_id,
                sender_user_id,
                expression,
                result,
            } => Self::CalculatorShared {
                channel_id,
                sender_user_id,
                expression,
                result,
            },
            RealtimeEvent::QuestionnaireUpdated { channel_id } => {
                Self::QuestionnaireUpdated { channel_id }
            }
            RealtimeEvent::DispatchStarted {
                batch_id,
                channel_id,
                queue_size,
                revision,
            } => Self::DispatchStarted {
                batch_id,
                channel_id,
                queue_size,
                revision,
            },
            RealtimeEvent::CandidateUpdated {
                batch_id,
                channel_id,
                attempt_id,
                store_id,
                position,
                status,
                ring_started_at,
                ring_expires_at,
                revision,
            } => Self::CandidateUpdated {
                batch_id,
                channel_id,
                attempt_id,
                store_id,
                position,
                status: status.as_str().to_string(),
                ring_started_at: ring_started_at.map(|value| value.to_rfc3339()),
                ring_expires_at: ring_expires_at.map(|value| value.to_rfc3339()),
                revision,
            },
            RealtimeEvent::IncomingRoutedCall {
                batch_id,
                channel_id,
                attempt_id,
                store_id,
                caller_id,
                call_type,
                questionnaire,
            } => Self::IncomingRoutedCall {
                batch_id,
                channel_id,
                attempt_id,
                store_id,
                caller_id,
                call_type: call_type.as_str().to_string(),
                questionnaire: questionnaire.into(),
            },
            RealtimeEvent::DispatchAccepted {
                batch_id,
                channel_id,
                attempt_id,
                accepted_by,
                revision,
            } => Self::DispatchAccepted {
                batch_id,
                channel_id,
                attempt_id,
                accepted_by,
                revision,
            },
            RealtimeEvent::DispatchFailed {
                batch_id,
                channel_id,
                reason,
                tried_count,
                revision,
            } => Self::DispatchFailed {
                batch_id,
                channel_id,
                reason: reason.as_str().to_string(),
                tried_count,
                revision,
            },
            RealtimeEvent::LocationSharingStarted {
                session_id,
                sharer_id,
                conversation_id,
                expires_at,
            } => Self::LocationSharingStarted {
                session_id,
                sharer_id,
                conversation_id,
                expires_at: expires_at.map(|value| value.to_rfc3339()),
            },
            RealtimeEvent::LocationUpdateReceived {
                session_id,
                sharer_id,
                coordinate,
                accuracy,
                heading,
                speed,
                timestamp,
            } => Self::LocationUpdateReceived {
                session_id,
                sharer_id,
                latitude: coordinate.latitude,
                longitude: coordinate.longitude,
                accuracy,
                heading,
                speed,
                timestamp: timestamp.to_rfc3339(),
            },
            RealtimeEvent::LocationSharingEnded {
                session_id,
                sharer_id,
            } => Self::LocationSharingEnded {
                session_id,
                sharer_id,
            },
            RealtimeEvent::InstantProductOffered {
                offer_id,
                conversation_id,
                sender_id,
                product_name,
                price,
                expires_at,
            } => Self::InstantProductOffered {
                offer_id,
                conversation_id,
                sender_id,
                product_name,
                price: render_amount(price),
                expires_at: expires_at.to_rfc3339(),
            },
            RealtimeEvent::InstantServiceOffered {
                offer_id,
                conversation_id,
                sender_id,
                service_name,
                price,
                expires_at,
            } => Self::InstantServiceOffered {
                offer_id,
                conversation_id,
                sender_id,
                service_name,
                price: render_amount(price),
                expires_at: expires_at.to_rfc3339(),
            },
            RealtimeEvent::ChatRequestReceived {
                request_id,
                store_id,
                keyword_id,
                message_text,
                expires_at,
            } => Self::ChatRequestReceived {
                request_id,
                store_id,
                keyword_id,
                message_text,
                expires_at: expires_at.to_rfc3339(),
            },
            RealtimeEvent::ChatRequestAccepted {
                request_id,
                store_id,
                conversation_id,
            } => Self::ChatRequestAccepted {
                request_id,
                store_id,
                conversation_id,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use kudicall_common::Currency;
    use kudicall_domain::calls::{
        CallIntentType, CallType, FrequencyType, LocationType, TerminalReason, UrgencyLevel,
        VendorQueueStatus,
    };
    use kudicall_domain::commerce::OrderStatus;
    use rust_decimal::dec;

    fn naira(amount: rust_decimal::Decimal) -> Money {
        Money::new(amount, Currency::Ngn).expect("within scale")
    }

    #[test]
    fn start_call_decodes_the_legacy_phone_number_envelope() {
        let message: WsClientMessage = serde_json::from_str(
            r#"{"type":"StartCall","id_type":"phone_number","callee_id":"+2348012345678"}"#,
        )
        .expect("valid StartCall message");
        match message {
            WsClientMessage::StartCall { id_type, callee_id } => {
                assert_eq!(id_type, "phone_number");
                assert_eq!(callee_id.as_deref(), Some("+2348012345678"));
            }
            WsClientMessage::Heartbeat {} | WsClientMessage::Custom { .. } => {
                panic!("expected StartCall")
            }
        }
    }

    #[test]
    fn offline_answer_has_a_stable_typed_wire_shape() {
        let call_id = CallId::generate();
        let json = serde_json::to_value(WsOutgoingMessage::from(
            RealtimeEvent::OfflineCallAnswered {
                call_id,
                channel_id: "offline-1".to_string(),
            },
        ))
        .unwrap();
        assert_eq!(json["type"], "OfflineCallAnswered");
        assert_eq!(json["call_id"], call_id.to_string());
        assert_eq!(json["channel_id"], "offline-1");
    }

    #[test]
    fn balance_updated_renders_money_as_a_padded_decimal_string_not_a_number() {
        let event = RealtimeEvent::BalanceUpdated {
            new_balance: naira(dec!(5000)),
            transaction_kind: "deposit".to_string(),
            amount: naira(dec!(1000.5)),
            transaction_id: LedgerTransactionId::generate(),
        };
        let message = WsOutgoingMessage::from(event);
        let json = serde_json::to_value(&message).unwrap();
        assert_eq!(json["type"], "BalanceUpdated");
        assert_eq!(json["new_balance"], "5000.00");
        assert_eq!(json["amount"], "1000.50");
    }

    #[test]
    fn order_status_updated_carries_the_stable_text_form() {
        let event = RealtimeEvent::OrderStatusUpdated {
            order_id: OrderId::generate(),
            new_status: OrderStatus::Cancelled,
        };
        let json = serde_json::to_value(WsOutgoingMessage::from(event)).unwrap();
        assert_eq!(json["new_status"], "cancelled");
    }

    #[test]
    fn vendor_cart_updated_contains_only_scoped_invalidation_metadata() {
        let store_id = StoreId::generate();
        let customer_user_id = UserId::generate();
        let json =
            serde_json::to_value(WsOutgoingMessage::from(RealtimeEvent::VendorCartUpdated {
                store_id,
                customer_user_id,
            }))
            .unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "type": "VendorCartUpdated", "store_id": store_id,
                "customer_user_id": customer_user_id
            })
        );
    }

    #[test]
    fn cart_updated_carries_no_extra_fields() {
        let event = RealtimeEvent::CartUpdated {
            cart_id: CartId::generate(),
        };
        let json = serde_json::to_value(WsOutgoingMessage::from(event)).unwrap();
        assert_eq!(json.as_object().unwrap().len(), 2); // "type" + "cart_id"
    }

    #[test]
    fn call_lifecycle_events_use_stable_wire_values() {
        let call_id = CallId::generate();
        let caller_id = UserId::generate();
        let accepted_by = UserId::generate();
        let declined_by = UserId::generate();
        let ended_by = UserId::generate();
        let events = [
            RealtimeEvent::IncomingCall {
                call_id,
                channel_id: "call-1".to_string(),
                caller_id,
                call_type: CallType::Audio,
            },
            RealtimeEvent::CallAccepted {
                call_id,
                channel_id: "call-2".to_string(),
                accepted_by,
            },
            RealtimeEvent::CallDeclined {
                channel_id: "call-3".to_string(),
                declined_by,
                reason: Some("unavailable".to_string()),
            },
            RealtimeEvent::CallEnded {
                channel_id: "call-4".to_string(),
                ended_by: Some(ended_by),
                reason: Some("completed".to_string()),
            },
            RealtimeEvent::QuestionnaireUpdated {
                channel_id: "call-5".to_string(),
            },
        ];

        let messages = events
            .into_iter()
            .map(WsOutgoingMessage::from)
            .map(|message| serde_json::to_value(message).unwrap())
            .collect::<Vec<_>>();

        assert_eq!(messages[0]["type"], "IncomingCall");
        assert_eq!(messages[0]["call_id"], call_id.to_string());
        assert_eq!(messages[0]["caller_id"], caller_id.to_string());
        assert_eq!(messages[0]["call_type"], "audio");
        assert_eq!(messages[1]["type"], "CallAccepted");
        assert_eq!(messages[1]["accepted_by"], accepted_by.to_string());
        assert_eq!(messages[2]["type"], "CallDeclined");
        assert_eq!(messages[2]["declined_by"], declined_by.to_string());
        assert_eq!(messages[2]["reason"], "unavailable");
        assert_eq!(messages[3]["type"], "CallEnded");
        assert_eq!(messages[3]["ended_by"], ended_by.to_string());
        assert_eq!(messages[3]["reason"], "completed");
        assert_eq!(messages[4]["type"], "QuestionnaireUpdated");
        assert_eq!(messages[4]["channel_id"], "call-5");
    }

    #[test]
    fn calculator_notice_has_authenticated_identity_and_explicit_scope() {
        let sender = UserId::generate();
        let json = serde_json::to_value(WsOutgoingMessage::from(RealtimeEvent::CalculatorShared {
            channel_id: "chosen-channel".into(),
            sender_user_id: sender,
            expression: "12 + 3".into(),
            result: "15".into(),
        }))
        .unwrap();
        assert_eq!(json["type"], "CalculatorShared");
        assert_eq!(json["channel_id"], "chosen-channel");
        assert_eq!(json["sender_user_id"], sender.to_string());
        assert_eq!(json["expression"], "12 + 3");
        assert_eq!(json["result"], "15");
        assert!(json.get("sender_name").is_none());
    }

    #[test]
    fn routing_events_use_stable_wire_values() {
        let batch_id = uuid::Uuid::new_v4();
        let attempt_id = VendorQueueAttemptId::generate();
        let store_id = StoreId::generate();
        let caller_id = UserId::generate();
        let accepted_by = UserId::generate();
        let started_at = Utc
            .with_ymd_and_hms(2026, 8, 31, 10, 0, 0)
            .single()
            .expect("valid timestamp");
        let expires_at = Utc
            .with_ymd_and_hms(2026, 8, 31, 10, 0, 30)
            .single()
            .expect("valid timestamp");

        let events = [
            RealtimeEvent::DispatchStarted {
                batch_id,
                channel_id: "routing-1".to_string(),
                queue_size: 4,
                revision: 2,
            },
            RealtimeEvent::CandidateUpdated {
                batch_id,
                channel_id: "routing-2".to_string(),
                attempt_id,
                store_id,
                position: 3,
                status: VendorQueueStatus::Ringing,
                ring_started_at: Some(started_at),
                ring_expires_at: Some(expires_at),
                revision: 7,
            },
            RealtimeEvent::IncomingRoutedCall {
                batch_id,
                channel_id: "routing-3".to_string(),
                attempt_id,
                store_id,
                caller_id,
                call_type: CallType::Video,
                questionnaire: Questionnaire {
                    intent_type: CallIntentType::ReadyToBuy,
                    request_description: "A confirmed request description".to_string(),
                    urgency_level: UrgencyLevel::VeryUrgent,
                    is_one_time: true,
                    location_type: Some(LocationType::Office),
                    frequency_type: FrequencyType::Once,
                    images: vec!["https://example.test/request.jpg".to_string()],
                },
            },
            RealtimeEvent::DispatchAccepted {
                batch_id,
                channel_id: "routing-4".to_string(),
                attempt_id,
                accepted_by,
                revision: 9,
            },
            RealtimeEvent::DispatchFailed {
                batch_id,
                channel_id: "routing-5".to_string(),
                reason: TerminalReason::AllTimedOut,
                tried_count: 6,
                revision: 11,
            },
        ];

        let messages = events
            .into_iter()
            .map(WsOutgoingMessage::from)
            .map(|message| serde_json::to_value(message).unwrap())
            .collect::<Vec<_>>();

        assert_eq!(messages[0]["type"], "DispatchStarted");
        assert_eq!(messages[1]["status"], "RINGING");
        assert_eq!(messages[1]["ring_started_at"], started_at.to_rfc3339());
        assert_eq!(messages[1]["ring_expires_at"], expires_at.to_rfc3339());
        assert_eq!(messages[2]["call_type"], "video");
        assert_eq!(messages[2]["questionnaire"]["intent_type"], "ready_to_buy");
        assert_eq!(messages[2]["questionnaire"]["urgency_level"], "very_urgent");
        assert_eq!(messages[2]["questionnaire"]["location_type"], "office");
        assert_eq!(messages[2]["questionnaire"]["frequency_type"], "once");
        assert_eq!(messages[3]["type"], "DispatchAccepted");
        assert_eq!(messages[4]["reason"], "all_timed_out");
    }

    #[test]
    fn location_sharing_events_use_stable_wire_values() {
        let session_id = LocationSharingSessionId::generate();
        let sharer_id = UserId::generate();
        let conversation_id = ConversationId::generate();
        let expires_at = Utc.with_ymd_and_hms(2026, 9, 9, 12, 0, 0).single().unwrap();
        let timestamp = Utc.with_ymd_and_hms(2026, 9, 9, 12, 0, 5).single().unwrap();

        let events = [
            RealtimeEvent::LocationSharingStarted {
                session_id,
                sharer_id,
                conversation_id: Some(conversation_id),
                expires_at: Some(expires_at),
            },
            RealtimeEvent::LocationUpdateReceived {
                session_id,
                sharer_id,
                coordinate: kudicall_domain::messaging::GeoCoordinate::parse(6.5244, 3.3792)
                    .unwrap(),
                accuracy: Some(10.0),
                heading: None,
                speed: None,
                timestamp,
            },
            RealtimeEvent::LocationSharingEnded {
                session_id,
                sharer_id,
            },
        ];

        let messages = events
            .into_iter()
            .map(WsOutgoingMessage::from)
            .map(|message| serde_json::to_value(message).unwrap())
            .collect::<Vec<_>>();

        assert_eq!(messages[0]["type"], "LocationSharingStarted");
        assert_eq!(messages[0]["session_id"], session_id.to_string());
        assert_eq!(messages[0]["conversation_id"], conversation_id.to_string());
        assert_eq!(messages[0]["expires_at"], expires_at.to_rfc3339());
        assert_eq!(messages[1]["type"], "LocationUpdateReceived");
        assert_eq!(messages[1]["latitude"], 6.5244);
        assert_eq!(messages[1]["longitude"], 3.3792);
        assert_eq!(messages[1]["accuracy"], 10.0);
        assert_eq!(messages[1]["timestamp"], timestamp.to_rfc3339());
        assert_eq!(messages[2]["type"], "LocationSharingEnded");
        assert_eq!(messages[2]["sharer_id"], sharer_id.to_string());
    }
}

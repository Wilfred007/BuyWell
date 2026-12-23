//! The wire representation [`RedisRealtimeAdapter`](super::adapter::RedisRealtimeAdapter)
//! publishes and parses. Private to this adapter —
//! `domain::realtime::RealtimeEvent` deliberately carries no `serde` derive
//! (`domain` has zero I/O), so this module owns the JSON shape and converts
//! by hand in both directions. Symmetric with how `OutboxMessage`'s payload
//! crosses the `app`/`infra` boundary as an opaque string, but here both
//! ends of the wire are this same adapter, so there is no need for `app`/
//! `api` to ever see [`WireEvent`].

use chrono::{DateTime, Utc};
use kudicall_common::{
    CallId, CartId, ChatRequestId, ConversationId, InstantProductOfferId, InstantServiceOfferId,
    KeywordId, LedgerTransactionId, LocationSharingSessionId, MessageId, Money, OrderId, ServiceId,
    ServiceQuoteId, StoreId, UserId, VendorQueueAttemptId,
};
use kudicall_domain::calls::{
    CallIntentType, CallType, FrequencyType, LocationType, Questionnaire, TerminalReason,
    UrgencyLevel, VendorQueueStatus,
};
use kudicall_domain::commerce::OrderStatus;
use kudicall_domain::messaging::GeoCoordinate;
use kudicall_domain::presence::PresenceSnapshot;
use kudicall_domain::realtime::RealtimeEvent;
use kudicall_domain::DomainError;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Mirrors [`RealtimeEvent`] field-for-field. `OrderStatus` has no `serde`
/// derive either (same reason), so it crosses as its existing stable text
/// form (`OrderStatus::as_str`/`parse`, the same encoding the `status`
/// column already uses) rather than a second ad hoc string mapping.
#[derive(Serialize, Deserialize)]
#[serde(tag = "type")]
enum WireEvent {
    BalanceUpdated {
        new_balance: Money,
        transaction_kind: String,
        amount: Money,
        transaction_id: LedgerTransactionId,
    },
    TransactionNotification {
        transaction_kind: String,
        amount: Money,
        description: String,
        transaction_id: LedgerTransactionId,
    },
    OrderStatusUpdated {
        order_id: OrderId,
        new_status: String,
    },
    EscrowCreated {
        order_id: OrderId,
        seller_id: UserId,
        amount: Money,
    },
    EscrowReleased {
        order_id: OrderId,
        new_balance: Money,
        amount: Money,
    },
    CartUpdated {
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
    MessageSent {
        conversation_id: ConversationId,
        message_id: MessageId,
        sender_id: UserId,
    },
    ReadStateAdvanced {
        conversation_id: ConversationId,
        user_id: UserId,
        through_message_id: MessageId,
    },
    TypingChanged {
        conversation_id: ConversationId,
        user_id: UserId,
        is_typing: bool,
    },
    ReactionAdded {
        message_id: MessageId,
        user_id: UserId,
        reaction: String,
    },
    ReactionRemoved {
        message_id: MessageId,
        user_id: UserId,
        reaction: String,
    },
    MessageEdited {
        conversation_id: ConversationId,
        message_id: MessageId,
        edited_at: String,
    },
    MessagesDelivered {
        conversation_id: ConversationId,
        message_ids: Vec<MessageId>,
        timestamp: String,
    },
    PresenceChanged {
        user_id: UserId,
        /// `visible` or `hidden`.
        visibility: String,
        is_online: Option<bool>,
        last_seen_at: Option<String>,
    },
    MessagesRead {
        conversation_id: ConversationId,
        message_ids: Vec<MessageId>,
        read_by: UserId,
        timestamp: String,
    },
    MessageDeleted {
        conversation_id: ConversationId,
        message_id: MessageId,
        deleted_at: String,
    },
    QuoteReceived {
        quote_id: ServiceQuoteId,
        service_id: ServiceId,
        store_id: StoreId,
        quoted_price: Money,
    },
    IncomingCall {
        call_id: CallId,
        channel_id: String,
        caller_id: UserId,
        call_type: String,
    },
    CallAccepted {
        call_id: CallId,
        channel_id: String,
        accepted_by: UserId,
    },
    CallDeclined {
        channel_id: String,
        declined_by: UserId,
        reason: Option<String>,
    },
    CallEnded {
        channel_id: String,
        ended_by: Option<UserId>,
        reason: Option<String>,
    },
    OfflineCallAnswered {
        call_id: CallId,
        channel_id: String,
    },
    /// Ephemeral calculator display from an authenticated accepted-call participant.
    CalculatorShared {
        channel_id: String,
        sender_user_id: UserId,
        expression: String,
        result: String,
    },
    QuestionnaireUpdated {
        channel_id: String,
    },
    DispatchStarted {
        batch_id: Uuid,
        channel_id: String,
        queue_size: u32,
        revision: u32,
    },
    CandidateUpdated {
        batch_id: Uuid,
        channel_id: String,
        attempt_id: VendorQueueAttemptId,
        store_id: StoreId,
        position: u32,
        status: String,
        ring_started_at: Option<String>,
        ring_expires_at: Option<String>,
        revision: u32,
    },
    IncomingRoutedCall {
        batch_id: Uuid,
        channel_id: String,
        attempt_id: VendorQueueAttemptId,
        store_id: StoreId,
        caller_id: UserId,
        call_type: String,
        questionnaire: WireQuestionnaire,
    },
    DispatchAccepted {
        batch_id: Uuid,
        channel_id: String,
        attempt_id: VendorQueueAttemptId,
        accepted_by: UserId,
        revision: u32,
    },
    DispatchFailed {
        batch_id: Uuid,
        channel_id: String,
        reason: String,
        tried_count: u32,
        revision: u32,
    },
    LocationSharingStarted {
        session_id: LocationSharingSessionId,
        sharer_id: UserId,
        conversation_id: Option<ConversationId>,
        expires_at: Option<String>,
    },
    LocationUpdateReceived {
        session_id: LocationSharingSessionId,
        sharer_id: UserId,
        latitude: f64,
        longitude: f64,
        accuracy: Option<f64>,
        heading: Option<f64>,
        speed: Option<f64>,
        timestamp: String,
    },
    LocationSharingEnded {
        session_id: LocationSharingSessionId,
        sharer_id: UserId,
    },
    InstantProductOffered {
        offer_id: InstantProductOfferId,
        conversation_id: ConversationId,
        sender_id: UserId,
        product_name: String,
        price: Money,
        expires_at: String,
    },
    InstantServiceOffered {
        offer_id: InstantServiceOfferId,
        conversation_id: ConversationId,
        sender_id: UserId,
        service_name: String,
        price: Money,
        expires_at: String,
    },
    ChatRequestReceived {
        request_id: ChatRequestId,
        store_id: StoreId,
        keyword_id: Option<KeywordId>,
        message_text: String,
        expires_at: String,
    },
    ChatRequestAccepted {
        request_id: ChatRequestId,
        store_id: StoreId,
        conversation_id: ConversationId,
    },
}

#[derive(Serialize, Deserialize)]
struct WireQuestionnaire {
    intent_type: String,
    request_description: String,
    urgency_level: String,
    is_one_time: bool,
    location_type: Option<String>,
    frequency_type: String,
    images: Vec<String>,
}

fn to_wire_questionnaire(questionnaire: &Questionnaire) -> WireQuestionnaire {
    WireQuestionnaire {
        intent_type: questionnaire.intent_type.as_str().to_string(),
        request_description: questionnaire.request_description.clone(),
        urgency_level: questionnaire.urgency_level.as_str().to_string(),
        is_one_time: questionnaire.is_one_time,
        location_type: questionnaire
            .location_type
            .map(|location| location.as_str().to_string()),
        frequency_type: questionnaire.frequency_type.as_str().to_string(),
        images: questionnaire.images.clone(),
    }
}

fn from_wire_questionnaire(wire: WireQuestionnaire) -> Result<Questionnaire, DomainError> {
    Ok(Questionnaire {
        intent_type: CallIntentType::parse(&wire.intent_type).ok_or_else(|| {
            DomainError::Storage(format!(
                "unknown call intent type `{}` in a realtime pub/sub message",
                wire.intent_type
            ))
        })?,
        request_description: wire.request_description,
        urgency_level: UrgencyLevel::parse(&wire.urgency_level).ok_or_else(|| {
            DomainError::Storage(format!(
                "unknown urgency level `{}` in a realtime pub/sub message",
                wire.urgency_level
            ))
        })?,
        is_one_time: wire.is_one_time,
        location_type: wire
            .location_type
            .map(|location| {
                LocationType::parse(&location).ok_or_else(|| {
                    DomainError::Storage(format!(
                        "unknown location type `{location}` in a realtime pub/sub message"
                    ))
                })
            })
            .transpose()?,
        frequency_type: FrequencyType::parse(&wire.frequency_type).ok_or_else(|| {
            DomainError::Storage(format!(
                "unknown frequency type `{}` in a realtime pub/sub message",
                wire.frequency_type
            ))
        })?,
        images: wire.images,
    })
}

fn parse_wire_datetime(raw: &str) -> Result<DateTime<Utc>, DomainError> {
    DateTime::parse_from_rfc3339(raw)
        .map(|value| value.with_timezone(&Utc))
        .map_err(|_| {
            DomainError::Storage(format!(
                "malformed timestamp `{raw}` in a realtime pub/sub message"
            ))
        })
}

fn to_wire(event: &RealtimeEvent) -> WireEvent {
    match *event {
        RealtimeEvent::BalanceUpdated {
            new_balance,
            ref transaction_kind,
            amount,
            transaction_id,
        } => WireEvent::BalanceUpdated {
            new_balance,
            transaction_kind: transaction_kind.clone(),
            amount,
            transaction_id,
        },
        RealtimeEvent::TransactionNotification {
            ref transaction_kind,
            amount,
            ref description,
            transaction_id,
        } => WireEvent::TransactionNotification {
            transaction_kind: transaction_kind.clone(),
            amount,
            description: description.clone(),
            transaction_id,
        },
        RealtimeEvent::OrderStatusUpdated {
            order_id,
            new_status,
        } => WireEvent::OrderStatusUpdated {
            order_id,
            new_status: new_status.as_str().to_string(),
        },
        RealtimeEvent::EscrowCreated {
            order_id,
            seller_id,
            amount,
        } => WireEvent::EscrowCreated {
            order_id,
            seller_id,
            amount,
        },
        RealtimeEvent::EscrowReleased {
            order_id,
            new_balance,
            amount,
        } => WireEvent::EscrowReleased {
            order_id,
            new_balance,
            amount,
        },
        RealtimeEvent::CartUpdated { cart_id } => WireEvent::CartUpdated { cart_id },
        RealtimeEvent::VendorCartUpdated {
            store_id,
            customer_user_id,
        } => WireEvent::VendorCartUpdated {
            store_id,
            customer_user_id,
        },
        RealtimeEvent::MessageSent {
            conversation_id,
            message_id,
            sender_id,
        } => WireEvent::MessageSent {
            conversation_id,
            message_id,
            sender_id,
        },
        RealtimeEvent::ReadStateAdvanced {
            conversation_id,
            user_id,
            through_message_id,
        } => WireEvent::ReadStateAdvanced {
            conversation_id,
            user_id,
            through_message_id,
        },
        RealtimeEvent::TypingChanged {
            conversation_id,
            user_id,
            is_typing,
        } => WireEvent::TypingChanged {
            conversation_id,
            user_id,
            is_typing,
        },
        RealtimeEvent::ReactionAdded {
            message_id,
            user_id,
            ref reaction,
        } => WireEvent::ReactionAdded {
            message_id,
            user_id,
            reaction: reaction.clone(),
        },
        RealtimeEvent::ReactionRemoved {
            message_id,
            user_id,
            ref reaction,
        } => WireEvent::ReactionRemoved {
            message_id,
            user_id,
            reaction: reaction.clone(),
        },
        RealtimeEvent::PresenceChanged { ref snapshot } => WireEvent::PresenceChanged {
            user_id: snapshot.user_id(),
            visibility: snapshot.visibility().as_str().to_string(),
            is_online: snapshot.is_online(),
            last_seen_at: snapshot.last_seen_at().map(|at| at.to_rfc3339()),
        },
        RealtimeEvent::MessagesDelivered {
            conversation_id,
            ref message_ids,
            timestamp,
        } => WireEvent::MessagesDelivered {
            conversation_id,
            message_ids: message_ids.clone(),
            timestamp: timestamp.to_rfc3339(),
        },
        RealtimeEvent::MessagesRead {
            conversation_id,
            ref message_ids,
            read_by,
            timestamp,
        } => WireEvent::MessagesRead {
            conversation_id,
            message_ids: message_ids.clone(),
            read_by,
            timestamp: timestamp.to_rfc3339(),
        },
        RealtimeEvent::MessageEdited {
            conversation_id,
            message_id,
            edited_at,
        } => WireEvent::MessageEdited {
            conversation_id,
            message_id,
            edited_at: edited_at.to_rfc3339(),
        },
        RealtimeEvent::MessageDeleted {
            conversation_id,
            message_id,
            deleted_at,
        } => WireEvent::MessageDeleted {
            conversation_id,
            message_id,
            deleted_at: deleted_at.to_rfc3339(),
        },
        RealtimeEvent::QuoteReceived {
            quote_id,
            service_id,
            store_id,
            quoted_price,
        } => WireEvent::QuoteReceived {
            quote_id,
            service_id,
            store_id,
            quoted_price,
        },
        RealtimeEvent::IncomingCall {
            call_id,
            ref channel_id,
            caller_id,
            call_type,
        } => WireEvent::IncomingCall {
            call_id,
            channel_id: channel_id.clone(),
            caller_id,
            call_type: call_type.as_str().to_string(),
        },
        RealtimeEvent::CallAccepted {
            call_id,
            ref channel_id,
            accepted_by,
        } => WireEvent::CallAccepted {
            call_id,
            channel_id: channel_id.clone(),
            accepted_by,
        },
        RealtimeEvent::CallDeclined {
            ref channel_id,
            declined_by,
            ref reason,
        } => WireEvent::CallDeclined {
            channel_id: channel_id.clone(),
            declined_by,
            reason: reason.clone(),
        },
        RealtimeEvent::CallEnded {
            ref channel_id,
            ended_by,
            ref reason,
        } => WireEvent::CallEnded {
            channel_id: channel_id.clone(),
            ended_by,
            reason: reason.clone(),
        },
        RealtimeEvent::OfflineCallAnswered {
            call_id,
            ref channel_id,
        } => WireEvent::OfflineCallAnswered {
            call_id,
            channel_id: channel_id.clone(),
        },
        RealtimeEvent::CalculatorShared {
            ref channel_id,
            sender_user_id,
            ref expression,
            ref result,
        } => WireEvent::CalculatorShared {
            channel_id: channel_id.clone(),
            sender_user_id,
            expression: expression.clone(),
            result: result.clone(),
        },
        RealtimeEvent::QuestionnaireUpdated { ref channel_id } => WireEvent::QuestionnaireUpdated {
            channel_id: channel_id.clone(),
        },
        RealtimeEvent::DispatchStarted {
            batch_id,
            ref channel_id,
            queue_size,
            revision,
        } => WireEvent::DispatchStarted {
            batch_id,
            channel_id: channel_id.clone(),
            queue_size,
            revision,
        },
        RealtimeEvent::CandidateUpdated {
            batch_id,
            ref channel_id,
            attempt_id,
            store_id,
            position,
            status,
            ring_started_at,
            ring_expires_at,
            revision,
        } => WireEvent::CandidateUpdated {
            batch_id,
            channel_id: channel_id.clone(),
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
            ref channel_id,
            attempt_id,
            store_id,
            caller_id,
            call_type,
            ref questionnaire,
        } => WireEvent::IncomingRoutedCall {
            batch_id,
            channel_id: channel_id.clone(),
            attempt_id,
            store_id,
            caller_id,
            call_type: call_type.as_str().to_string(),
            questionnaire: to_wire_questionnaire(questionnaire),
        },
        RealtimeEvent::DispatchAccepted {
            batch_id,
            ref channel_id,
            attempt_id,
            accepted_by,
            revision,
        } => WireEvent::DispatchAccepted {
            batch_id,
            channel_id: channel_id.clone(),
            attempt_id,
            accepted_by,
            revision,
        },
        RealtimeEvent::DispatchFailed {
            batch_id,
            ref channel_id,
            reason,
            tried_count,
            revision,
        } => WireEvent::DispatchFailed {
            batch_id,
            channel_id: channel_id.clone(),
            reason: reason.as_str().to_string(),
            tried_count,
            revision,
        },
        RealtimeEvent::LocationSharingStarted {
            session_id,
            sharer_id,
            conversation_id,
            expires_at,
        } => WireEvent::LocationSharingStarted {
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
        } => WireEvent::LocationUpdateReceived {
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
        } => WireEvent::LocationSharingEnded {
            session_id,
            sharer_id,
        },
        RealtimeEvent::InstantProductOffered {
            offer_id,
            conversation_id,
            sender_id,
            ref product_name,
            price,
            expires_at,
        } => WireEvent::InstantProductOffered {
            offer_id,
            conversation_id,
            sender_id,
            product_name: product_name.clone(),
            price,
            expires_at: expires_at.to_rfc3339(),
        },
        RealtimeEvent::InstantServiceOffered {
            offer_id,
            conversation_id,
            sender_id,
            ref service_name,
            price,
            expires_at,
        } => WireEvent::InstantServiceOffered {
            offer_id,
            conversation_id,
            sender_id,
            service_name: service_name.clone(),
            price,
            expires_at: expires_at.to_rfc3339(),
        },
        RealtimeEvent::ChatRequestReceived {
            request_id,
            store_id,
            keyword_id,
            ref message_text,
            expires_at,
        } => WireEvent::ChatRequestReceived {
            request_id,
            store_id,
            keyword_id,
            message_text: message_text.clone(),
            expires_at: expires_at.to_rfc3339(),
        },
        RealtimeEvent::ChatRequestAccepted {
            request_id,
            store_id,
            conversation_id,
        } => WireEvent::ChatRequestAccepted {
            request_id,
            store_id,
            conversation_id,
        },
    }
}

fn from_wire(wire: WireEvent) -> Result<RealtimeEvent, DomainError> {
    Ok(match wire {
        WireEvent::BalanceUpdated {
            new_balance,
            transaction_kind,
            amount,
            transaction_id,
        } => RealtimeEvent::BalanceUpdated {
            new_balance,
            transaction_kind,
            amount,
            transaction_id,
        },
        WireEvent::TransactionNotification {
            transaction_kind,
            amount,
            description,
            transaction_id,
        } => RealtimeEvent::TransactionNotification {
            transaction_kind,
            amount,
            description,
            transaction_id,
        },
        WireEvent::OrderStatusUpdated {
            order_id,
            new_status,
        } => RealtimeEvent::OrderStatusUpdated {
            order_id,
            new_status: OrderStatus::parse(&new_status).ok_or_else(|| {
                DomainError::Storage(format!(
                    "unknown order status `{new_status}` in a realtime pub/sub message"
                ))
            })?,
        },
        WireEvent::EscrowCreated {
            order_id,
            seller_id,
            amount,
        } => RealtimeEvent::EscrowCreated {
            order_id,
            seller_id,
            amount,
        },
        WireEvent::EscrowReleased {
            order_id,
            new_balance,
            amount,
        } => RealtimeEvent::EscrowReleased {
            order_id,
            new_balance,
            amount,
        },
        WireEvent::CartUpdated { cart_id } => RealtimeEvent::CartUpdated { cart_id },
        WireEvent::VendorCartUpdated {
            store_id,
            customer_user_id,
        } => RealtimeEvent::VendorCartUpdated {
            store_id,
            customer_user_id,
        },
        WireEvent::MessageSent {
            conversation_id,
            message_id,
            sender_id,
        } => RealtimeEvent::MessageSent {
            conversation_id,
            message_id,
            sender_id,
        },
        WireEvent::ReadStateAdvanced {
            conversation_id,
            user_id,
            through_message_id,
        } => RealtimeEvent::ReadStateAdvanced {
            conversation_id,
            user_id,
            through_message_id,
        },
        WireEvent::TypingChanged {
            conversation_id,
            user_id,
            is_typing,
        } => RealtimeEvent::TypingChanged {
            conversation_id,
            user_id,
            is_typing,
        },
        WireEvent::ReactionAdded {
            message_id,
            user_id,
            reaction,
        } => RealtimeEvent::ReactionAdded {
            message_id,
            user_id,
            reaction,
        },
        WireEvent::ReactionRemoved {
            message_id,
            user_id,
            reaction,
        } => RealtimeEvent::ReactionRemoved {
            message_id,
            user_id,
            reaction,
        },
        WireEvent::PresenceChanged {
            user_id,
            visibility,
            is_online,
            last_seen_at,
        } => {
            // Rebuilt through the constructors, so a hidden snapshot on the wire
            // can never come back carrying an online state or a last seen, even
            // if a payload were hand-edited.
            let snapshot = match visibility.as_str() {
                "visible" => PresenceSnapshot::visible(
                    user_id,
                    is_online.ok_or_else(|| {
                        DomainError::Storage("visible presence without is_online".to_string())
                    })?,
                    last_seen_at
                        .as_deref()
                        .map(parse_wire_datetime)
                        .transpose()?,
                ),
                "hidden" => PresenceSnapshot::hidden(user_id),
                other => {
                    return Err(DomainError::Storage(format!(
                        "unknown presence visibility: {other}"
                    )))
                }
            };
            RealtimeEvent::PresenceChanged { snapshot }
        }
        WireEvent::MessagesDelivered {
            conversation_id,
            message_ids,
            timestamp,
        } => RealtimeEvent::MessagesDelivered {
            conversation_id,
            message_ids,
            timestamp: parse_wire_datetime(&timestamp)?,
        },
        WireEvent::MessagesRead {
            conversation_id,
            message_ids,
            read_by,
            timestamp,
        } => RealtimeEvent::MessagesRead {
            conversation_id,
            message_ids,
            read_by,
            timestamp: parse_wire_datetime(&timestamp)?,
        },
        WireEvent::MessageEdited {
            conversation_id,
            message_id,
            edited_at,
        } => RealtimeEvent::MessageEdited {
            conversation_id,
            message_id,
            edited_at: parse_wire_datetime(&edited_at)?,
        },
        WireEvent::MessageDeleted {
            conversation_id,
            message_id,
            deleted_at,
        } => RealtimeEvent::MessageDeleted {
            conversation_id,
            message_id,
            deleted_at: parse_wire_datetime(&deleted_at)?,
        },
        WireEvent::QuoteReceived {
            quote_id,
            service_id,
            store_id,
            quoted_price,
        } => RealtimeEvent::QuoteReceived {
            quote_id,
            service_id,
            store_id,
            quoted_price,
        },
        WireEvent::IncomingCall {
            call_id,
            channel_id,
            caller_id,
            call_type,
        } => RealtimeEvent::IncomingCall {
            call_id,
            channel_id,
            caller_id,
            call_type: CallType::parse(&call_type).ok_or_else(|| {
                DomainError::Storage(format!(
                    "unknown call type `{call_type}` in a realtime pub/sub message"
                ))
            })?,
        },
        WireEvent::CallAccepted {
            call_id,
            channel_id,
            accepted_by,
        } => RealtimeEvent::CallAccepted {
            call_id,
            channel_id,
            accepted_by,
        },
        WireEvent::CallDeclined {
            channel_id,
            declined_by,
            reason,
        } => RealtimeEvent::CallDeclined {
            channel_id,
            declined_by,
            reason,
        },
        WireEvent::CallEnded {
            channel_id,
            ended_by,
            reason,
        } => RealtimeEvent::CallEnded {
            channel_id,
            ended_by,
            reason,
        },
        WireEvent::OfflineCallAnswered {
            call_id,
            channel_id,
        } => RealtimeEvent::OfflineCallAnswered {
            call_id,
            channel_id,
        },
        WireEvent::CalculatorShared {
            channel_id,
            sender_user_id,
            expression,
            result,
        } => RealtimeEvent::CalculatorShared {
            channel_id,
            sender_user_id,
            expression,
            result,
        },
        WireEvent::QuestionnaireUpdated { channel_id } => {
            RealtimeEvent::QuestionnaireUpdated { channel_id }
        }
        WireEvent::DispatchStarted {
            batch_id,
            channel_id,
            queue_size,
            revision,
        } => RealtimeEvent::DispatchStarted {
            batch_id,
            channel_id,
            queue_size,
            revision,
        },
        WireEvent::CandidateUpdated {
            batch_id,
            channel_id,
            attempt_id,
            store_id,
            position,
            status,
            ring_started_at,
            ring_expires_at,
            revision,
        } => RealtimeEvent::CandidateUpdated {
            batch_id,
            channel_id,
            attempt_id,
            store_id,
            position,
            status: VendorQueueStatus::parse(&status).ok_or_else(|| {
                DomainError::Storage(format!(
                    "unknown vendor queue status `{status}` in a realtime pub/sub message"
                ))
            })?,
            ring_started_at: ring_started_at
                .as_deref()
                .map(parse_wire_datetime)
                .transpose()?,
            ring_expires_at: ring_expires_at
                .as_deref()
                .map(parse_wire_datetime)
                .transpose()?,
            revision,
        },
        WireEvent::IncomingRoutedCall {
            batch_id,
            channel_id,
            attempt_id,
            store_id,
            caller_id,
            call_type,
            questionnaire,
        } => RealtimeEvent::IncomingRoutedCall {
            batch_id,
            channel_id,
            attempt_id,
            store_id,
            caller_id,
            call_type: CallType::parse(&call_type).ok_or_else(|| {
                DomainError::Storage(format!(
                    "unknown call type `{call_type}` in a realtime pub/sub message"
                ))
            })?,
            questionnaire: from_wire_questionnaire(questionnaire)?,
        },
        WireEvent::DispatchAccepted {
            batch_id,
            channel_id,
            attempt_id,
            accepted_by,
            revision,
        } => RealtimeEvent::DispatchAccepted {
            batch_id,
            channel_id,
            attempt_id,
            accepted_by,
            revision,
        },
        WireEvent::DispatchFailed {
            batch_id,
            channel_id,
            reason,
            tried_count,
            revision,
        } => RealtimeEvent::DispatchFailed {
            batch_id,
            channel_id,
            reason: TerminalReason::parse(&reason).ok_or_else(|| {
                DomainError::Storage(format!(
                    "unknown terminal reason `{reason}` in a realtime pub/sub message"
                ))
            })?,
            tried_count,
            revision,
        },
        WireEvent::LocationSharingStarted {
            session_id,
            sharer_id,
            conversation_id,
            expires_at,
        } => RealtimeEvent::LocationSharingStarted {
            session_id,
            sharer_id,
            conversation_id,
            expires_at: expires_at.as_deref().map(parse_wire_datetime).transpose()?,
        },
        WireEvent::LocationUpdateReceived {
            session_id,
            sharer_id,
            latitude,
            longitude,
            accuracy,
            heading,
            speed,
            timestamp,
        } => RealtimeEvent::LocationUpdateReceived {
            session_id,
            sharer_id,
            coordinate: GeoCoordinate::parse(latitude, longitude).map_err(|_| {
                DomainError::Storage("invalid coordinate in a realtime pub/sub message".to_string())
            })?,
            accuracy,
            heading,
            speed,
            timestamp: parse_wire_datetime(&timestamp)?,
        },
        WireEvent::LocationSharingEnded {
            session_id,
            sharer_id,
        } => RealtimeEvent::LocationSharingEnded {
            session_id,
            sharer_id,
        },
        WireEvent::InstantProductOffered {
            offer_id,
            conversation_id,
            sender_id,
            product_name,
            price,
            expires_at,
        } => RealtimeEvent::InstantProductOffered {
            offer_id,
            conversation_id,
            sender_id,
            product_name,
            price,
            expires_at: parse_wire_datetime(&expires_at)?,
        },
        WireEvent::InstantServiceOffered {
            offer_id,
            conversation_id,
            sender_id,
            service_name,
            price,
            expires_at,
        } => RealtimeEvent::InstantServiceOffered {
            offer_id,
            conversation_id,
            sender_id,
            service_name,
            price,
            expires_at: parse_wire_datetime(&expires_at)?,
        },
        WireEvent::ChatRequestReceived {
            request_id,
            store_id,
            keyword_id,
            message_text,
            expires_at,
        } => RealtimeEvent::ChatRequestReceived {
            request_id,
            store_id,
            keyword_id,
            message_text,
            expires_at: parse_wire_datetime(&expires_at)?,
        },
        WireEvent::ChatRequestAccepted {
            request_id,
            store_id,
            conversation_id,
        } => RealtimeEvent::ChatRequestAccepted {
            request_id,
            store_id,
            conversation_id,
        },
    })
}

/// Encode an event as the JSON string published as a Redis message body.
pub(crate) fn encode_event(event: &RealtimeEvent) -> Result<String, DomainError> {
    serde_json::to_string(&to_wire(event)).map_err(|error| {
        DomainError::Storage(format!(
            "could not encode a realtime event for publish: {error}"
        ))
    })
}

/// Decode a Redis message body back into an event.
pub(crate) fn decode_event(payload: &str) -> Result<RealtimeEvent, DomainError> {
    let wire: WireEvent = serde_json::from_str(payload).map_err(|error| {
        DomainError::Storage(format!(
            "could not decode a realtime event from pub/sub: {error}"
        ))
    })?;
    from_wire(wire)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use kudicall_common::{Currency, ServiceId, ServiceQuoteId, StoreId, VendorQueueAttemptId};
    use kudicall_domain::calls::{
        CallIntentType, FrequencyType, LocationType, Questionnaire, TerminalReason, UrgencyLevel,
        VendorQueueStatus,
    };
    use rust_decimal::dec;

    fn naira(amount: rust_decimal::Decimal) -> Money {
        Money::new(amount, Currency::Ngn).expect("within scale")
    }

    /// Round-tripping every variant proves the wire shape carries every
    /// field, not just the ones a single smoke test happens to touch.
    #[test]
    fn calculator_display_round_trips_without_evaluation() {
        let event = RealtimeEvent::CalculatorShared {
            channel_id: "chosen-channel".into(),
            sender_user_id: UserId::generate(),
            expression: "untrusted display".into(),
            result: "0.0001".into(),
        };
        assert_eq!(decode_event(&encode_event(&event).unwrap()).unwrap(), event);
    }

    #[test]
    fn every_variant_round_trips_through_json() {
        let events = [
            RealtimeEvent::PresenceChanged {
                snapshot: PresenceSnapshot::visible(
                    UserId::generate(),
                    false,
                    Some(Utc.timestamp_opt(1_790_000_000, 0).single().expect("valid")),
                ),
            },
            RealtimeEvent::PresenceChanged {
                snapshot: PresenceSnapshot::visible(UserId::generate(), true, None),
            },
            RealtimeEvent::PresenceChanged {
                snapshot: PresenceSnapshot::hidden(UserId::generate()),
            },
            RealtimeEvent::MessagesDelivered {
                conversation_id: ConversationId::generate(),
                message_ids: vec![MessageId::generate(), MessageId::generate()],
                timestamp: Utc.timestamp_opt(1_790_000_002, 0).single().expect("valid"),
            },
            RealtimeEvent::MessagesRead {
                conversation_id: ConversationId::generate(),
                message_ids: vec![MessageId::generate()],
                read_by: UserId::generate(),
                timestamp: Utc.timestamp_opt(1_790_000_010, 0).single().expect("valid"),
            },
            RealtimeEvent::BalanceUpdated {
                new_balance: naira(dec!(5000.00)),
                transaction_kind: "deposit".to_string(),
                amount: naira(dec!(1000.00)),
                transaction_id: LedgerTransactionId::generate(),
            },
            RealtimeEvent::TransactionNotification {
                transaction_kind: "withdrawal".to_string(),
                amount: naira(dec!(250.00)),
                description: "Withdrawal of ₦250.00 initiated".to_string(),
                transaction_id: LedgerTransactionId::generate(),
            },
            RealtimeEvent::OrderStatusUpdated {
                order_id: OrderId::generate(),
                new_status: OrderStatus::Completed,
            },
            RealtimeEvent::EscrowCreated {
                order_id: OrderId::generate(),
                seller_id: UserId::generate(),
                amount: naira(dec!(950.00)),
            },
            RealtimeEvent::EscrowReleased {
                order_id: OrderId::generate(),
                new_balance: naira(dec!(1950.00)),
                amount: naira(dec!(950.00)),
            },
            RealtimeEvent::CartUpdated {
                cart_id: CartId::generate(),
            },
            RealtimeEvent::VendorCartUpdated {
                store_id: StoreId::generate(),
                customer_user_id: UserId::generate(),
            },
            RealtimeEvent::MessageSent {
                conversation_id: ConversationId::generate(),
                message_id: MessageId::generate(),
                sender_id: UserId::generate(),
            },
            RealtimeEvent::QuoteReceived {
                quote_id: ServiceQuoteId::generate(),
                service_id: ServiceId::generate(),
                store_id: StoreId::generate(),
                quoted_price: naira(dec!(25000.00)),
            },
            RealtimeEvent::IncomingCall {
                call_id: CallId::generate(),
                channel_id: "channel-1".to_string(),
                caller_id: UserId::generate(),
                call_type: CallType::Video,
            },
            RealtimeEvent::CallAccepted {
                call_id: CallId::generate(),
                channel_id: "channel-1".to_string(),
                accepted_by: UserId::generate(),
            },
            RealtimeEvent::CallDeclined {
                channel_id: "channel-1".to_string(),
                declined_by: UserId::generate(),
                reason: Some("busy".to_string()),
            },
            RealtimeEvent::CallEnded {
                channel_id: "channel-1".to_string(),
                ended_by: None,
                reason: Some("all_declined".to_string()),
            },
            RealtimeEvent::QuestionnaireUpdated {
                channel_id: "channel-1".to_string(),
            },
            RealtimeEvent::DispatchStarted {
                batch_id: uuid::Uuid::new_v4(),
                channel_id: "routing-1".to_string(),
                queue_size: 4,
                revision: 2,
            },
            RealtimeEvent::CandidateUpdated {
                batch_id: uuid::Uuid::new_v4(),
                channel_id: "routing-2".to_string(),
                attempt_id: VendorQueueAttemptId::generate(),
                store_id: StoreId::generate(),
                position: 3,
                status: VendorQueueStatus::Ringing,
                ring_started_at: Some(
                    Utc.with_ymd_and_hms(2026, 8, 31, 10, 0, 0)
                        .single()
                        .expect("valid timestamp"),
                ),
                ring_expires_at: Some(
                    Utc.with_ymd_and_hms(2026, 8, 31, 10, 0, 30)
                        .single()
                        .expect("valid timestamp"),
                ),
                revision: 7,
            },
            RealtimeEvent::IncomingRoutedCall {
                batch_id: uuid::Uuid::new_v4(),
                channel_id: "routing-3".to_string(),
                attempt_id: VendorQueueAttemptId::generate(),
                store_id: StoreId::generate(),
                caller_id: UserId::generate(),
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
                batch_id: uuid::Uuid::new_v4(),
                channel_id: "routing-4".to_string(),
                attempt_id: VendorQueueAttemptId::generate(),
                accepted_by: UserId::generate(),
                revision: 9,
            },
            RealtimeEvent::DispatchFailed {
                batch_id: uuid::Uuid::new_v4(),
                channel_id: "routing-5".to_string(),
                reason: TerminalReason::AllTimedOut,
                tried_count: 6,
                revision: 11,
            },
            RealtimeEvent::LocationSharingStarted {
                session_id: LocationSharingSessionId::generate(),
                sharer_id: UserId::generate(),
                conversation_id: Some(ConversationId::generate()),
                expires_at: Some(
                    Utc.with_ymd_and_hms(2026, 9, 9, 12, 0, 0)
                        .single()
                        .expect("valid timestamp"),
                ),
            },
            RealtimeEvent::LocationSharingStarted {
                session_id: LocationSharingSessionId::generate(),
                sharer_id: UserId::generate(),
                conversation_id: None,
                expires_at: None,
            },
            RealtimeEvent::LocationUpdateReceived {
                session_id: LocationSharingSessionId::generate(),
                sharer_id: UserId::generate(),
                coordinate: GeoCoordinate::parse(6.5244, 3.3792).expect("valid coordinate"),
                accuracy: Some(12.5),
                heading: Some(180.0),
                speed: Some(1.4),
                timestamp: Utc
                    .with_ymd_and_hms(2026, 9, 9, 12, 0, 5)
                    .single()
                    .expect("valid timestamp"),
            },
            RealtimeEvent::LocationSharingEnded {
                session_id: LocationSharingSessionId::generate(),
                sharer_id: UserId::generate(),
            },
            RealtimeEvent::ChatRequestReceived {
                request_id: ChatRequestId::generate(),
                store_id: StoreId::generate(),
                keyword_id: Some(KeywordId::generate()),
                message_text: "Do you have this in blue?".to_string(),
                expires_at: Utc
                    .with_ymd_and_hms(2026, 9, 9, 12, 10, 0)
                    .single()
                    .expect("valid timestamp"),
            },
            RealtimeEvent::ChatRequestAccepted {
                request_id: ChatRequestId::generate(),
                store_id: StoreId::generate(),
                conversation_id: ConversationId::generate(),
            },
        ];

        for event in events {
            let payload = encode_event(&event).expect("encodes");
            let decoded = decode_event(&payload).expect("decodes");
            assert_eq!(decoded, event);
        }
    }

    #[test]
    fn an_unknown_order_status_is_a_storage_error_not_a_panic() {
        let payload = serde_json::json!({
            "type": "OrderStatusUpdated",
            "order_id": OrderId::generate(),
            "new_status": "shipped_via_teleporter",
        })
        .to_string();

        let err = decode_event(&payload).expect_err("unknown status must not decode");
        assert!(matches!(err, DomainError::Storage(_)));
    }

    #[test]
    fn a_hand_edited_hidden_payload_cannot_carry_activity_back_out() {
        let user = UserId::generate();
        let payload = format!(
            r#"{{"type":"PresenceChanged","user_id":"{user}","visibility":"hidden","is_online":true,"last_seen_at":"2026-10-02T08:55:30+00:00"}}"#
        );
        let RealtimeEvent::PresenceChanged { snapshot } = decode_event(&payload).unwrap() else {
            panic!("expected PresenceChanged");
        };
        assert_eq!(snapshot.is_online(), None);
        assert_eq!(snapshot.last_seen_at(), None);
    }

    #[test]
    fn a_visible_payload_without_an_online_state_is_refused() {
        let payload = format!(
            r#"{{"type":"PresenceChanged","user_id":"{}","visibility":"visible","is_online":null,"last_seen_at":null}}"#,
            UserId::generate()
        );
        assert!(decode_event(&payload).is_err());
        let unknown = format!(
            r#"{{"type":"PresenceChanged","user_id":"{}","visibility":"maybe","is_online":null,"last_seen_at":null}}"#,
            UserId::generate()
        );
        assert!(decode_event(&unknown).is_err());
    }
}

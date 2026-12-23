//! DTOs for the messaging endpoints (`/v1/messaging/*`).

use std::str::FromStr;

use actix_web::body::BoxBody;
use actix_web::{HttpRequest, HttpResponse, Responder};
use kudicall_app::messaging::add_participant::AddParticipantCommand;
use kudicall_app::messaging::advance_read_state::AdvanceReadCommand;
use kudicall_app::messaging::assign_conversation::AssignConversationCommand;
use kudicall_app::messaging::change_reaction::{ChangeReactionCommand, ReactionChange};
use kudicall_app::messaging::create_direct_conversation::{
    CreateDirectConversationCommand, DirectTarget,
};
use kudicall_app::messaging::create_group_conversation::CreateGroupConversationCommand;
use kudicall_app::messaging::delete_message::DeleteMessageCommand;
use kudicall_app::messaging::edit_message::EditMessageCommand;
use kudicall_app::messaging::forward_message::ForwardMessageCommand;
use kudicall_app::messaging::get_conversation::GetConversationResult;
use kudicall_app::messaging::get_conversation_livekit_token::ConversationRoomAccess;
use kudicall_app::messaging::list_broadcast_recipients::ListBroadcastRecipientsCommand;
use kudicall_app::messaging::list_messages::ListMessagesCommand;
use kudicall_app::messaging::mark_instant_product_offer_converted::MarkInstantProductOfferConvertedCommand;
use kudicall_app::messaging::publish_typing::PublishTypingCommand;
use kudicall_app::messaging::reply_to_message::ReplyToMessageCommand;
use kudicall_app::messaging::request_money::RequestMoneyCommand;
use kudicall_app::messaging::resolve_conversation::ResolveConversationCommand;
use kudicall_app::messaging::respond_to_instant_product_offer::RespondToInstantProductOfferCommand;
use kudicall_app::messaging::respond_to_instant_service_offer::RespondToInstantServiceOfferCommand;
use kudicall_app::messaging::send_attachment::SendAttachmentCommand;
use kudicall_app::messaging::send_broadcast::SendBroadcastCommand;
use kudicall_app::messaging::send_instant_product_offer::SendInstantProductOfferCommand;
use kudicall_app::messaging::send_instant_service_offer::SendInstantServiceOfferCommand;
use kudicall_app::messaging::send_location_update::SendLocationUpdateCommand;
use kudicall_app::messaging::send_message::SendMessageCommand;
use kudicall_app::messaging::start_location_sharing::StartLocationSharingCommand;
use kudicall_app::messaging::transfer_conversation::TransferConversationCommand;
use kudicall_app::messaging::transfer_money::TransferMoneyCommand;
use kudicall_app::messaging::unassign_conversation::UnassignConversationCommand;
use kudicall_common::{
    ConversationId, Currency, IdempotencyKey, InstantProductOfferId, LocationSharingSessionId,
    MediaId, MessageId, Money, StoreId, UserId,
};
use kudicall_domain::messaging::RequestMoneyReceipt;
use kudicall_domain::messaging::{
    BroadcastReceipt, BroadcastRecipient, ChatAssignment, Conversation, ConversationKind,
    ConversationReadState, ConversationSummary, InstantProductOffer, InstantServiceOffer,
    LocationSharingSession, LocationUpdate, MessageDetail, MessageKind, MessageReaction, Reaction,
    TeamMemberWorkload,
};
use kudicall_domain::wallet::port::RequestFingerprint;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};
use validator::Validate;

use crate::error::{ApiError, FieldError};
use crate::image_url::ImageUrls;

/// Parses a UUID out of a request field. A client-supplied string is
/// untrusted input, not a domain id yet — this is the boundary where it
/// becomes one. Mirrors `contact_groups::dto::parse_target_user_id`.
fn parse_uuid_field(field: &'static str, raw: &str) -> Result<uuid::Uuid, ApiError> {
    raw.parse::<uuid::Uuid>().map_err(|_| {
        ApiError::validation(vec![FieldError {
            field: field.to_string(),
            message: "must be a valid UUID".to_string(),
        }])
    })
}

/// Whether a new conversation is a 1:1 direct conversation or a named group.
#[derive(Debug, Clone, Copy, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConversationKindDto {
    /// A 1:1 conversation with exactly one other user.
    Direct,
    /// A named conversation with two or more participants.
    Group,
}

/// A new conversation. `kind` decides which other fields are required:
/// `direct` needs `other_user_id`; `group` needs `name` and a non-empty
/// `participant_ids` (the *other* members to invite — do not include
/// yourself, you're added automatically).
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct CreateConversationRequest {
    /// `direct` or `group`.
    pub kind: ConversationKindDto,
    /// For `kind: direct`: the other participant's user id. Give this **or**
    /// `store_id`, not both.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub other_user_id: Option<String>,
    /// For `kind: direct`: start (or resume) a chat with this store. The server
    /// picks the other participant, the store's owner, and tags the
    /// conversation with the store. Asking again returns the same conversation.
    /// Give this **or** `other_user_id`, not both.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub store_id: Option<String>,
    /// Required for `kind: group`. The conversation's display name.
    #[validate(length(min = 1, max = 255))]
    #[schema(example = "Weekend trip")]
    pub name: Option<String>,
    /// Required (non-empty) for `kind: group`. The other members to invite.
    pub participant_ids: Option<Vec<String>>,
}

/// A conversation, without its participant list.
#[derive(Debug, Serialize, ToSchema)]
pub struct ConversationResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    #[schema(example = "direct")]
    pub kind: String,
    #[schema(example = "Weekend trip")]
    pub name: Option<String>,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub creator_id: String,
    /// The store this conversation is with, or `null` for a personal chat or a
    /// group.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub store_id: Option<String>,
    #[schema(example = "2026-08-05T12:00:00Z")]
    pub created_at: String,
}

impl From<Conversation> for ConversationResponse {
    fn from(c: Conversation) -> Self {
        Self {
            id: c.id.to_string(),
            kind: c.kind.as_str().to_string(),
            name: c.name.map(|n| n.as_str().to_string()),
            creator_id: c.creator_id.to_string(),
            store_id: c.store_id.map(|id| id.to_string()),
            created_at: c.created_at.to_rfc3339(),
        }
    }
}

/// Wraps [`ConversationResponse`] for the create endpoint only, which
/// responds **201 Created** — the conversation was just persisted (or
/// resolved to an existing direct one), distinct from the plain `200` every
/// other conversation route returns. Mirrors `AddressCreated`.
pub struct ConversationCreated(pub ConversationResponse);

impl Responder for ConversationCreated {
    type Body = BoxBody;

    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Created().json(self.0)
    }
}

/// A conversation together with its current participants.
#[derive(Debug, Serialize, ToSchema)]
pub struct ConversationWithParticipantsResponse {
    #[serde(flatten)]
    pub conversation: ConversationResponse,
    pub participant_ids: Vec<String>,
}

impl From<GetConversationResult> for ConversationWithParticipantsResponse {
    fn from(result: GetConversationResult) -> Self {
        Self {
            participant_ids: result
                .participants
                .into_iter()
                .map(|p| p.user_id.to_string())
                .collect(),
            conversation: result.conversation.into(),
        }
    }
}

/// The caller's conversations.
#[derive(Debug, Serialize, ToSchema)]
pub struct ListConversationsResponse {
    pub conversations: Vec<ConversationResponse>,
}

/// The other person in a direct conversation.
#[derive(Debug, Serialize, ToSchema)]
pub struct ConversationPersonResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    /// First and last name joined, or `null` if they have set neither.
    #[schema(example = "Ada Okafor")]
    pub name: Option<String>,
    /// Their profile image id, or `null`. An id, not a URL, like the profile
    /// endpoint returns. Use `profile_image_url` to display it.
    #[schema(example = "8f1c2a4e-3b5d-4c6f-9a7b-1d2e3f405162")]
    pub profile_image_id: Option<String>,
    /// A loadable URL for their profile image, or `null` if they have none.
    /// The key is always present.
    #[schema(
        example = "https://imagedelivery.net/acct/8f1c2a4e-3b5d-4c6f-9a7b-1d2e3f405162/public"
    )]
    pub profile_image_url: Option<String>,
}

impl ConversationPersonResponse {
    /// Join the first and last name and turn the image id into a URL.
    fn from_person(p: kudicall_domain::messaging::ConversationPerson, images: &ImageUrls) -> Self {
        let name = [p.first_name.as_deref(), p.last_name.as_deref()]
            .into_iter()
            .flatten()
            .map(str::trim)
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        Self {
            id: p.id.to_string(),
            name: (!name.is_empty()).then_some(name),
            profile_image_url: images.profile_image(p.profile_image_id.as_deref()),
            profile_image_id: p.profile_image_id,
        }
    }
}

/// The newest message in a conversation.
#[derive(Debug, Serialize, ToSchema)]
pub struct ConversationLastMessageResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub sender_id: String,
    /// `text`, `audio`, `file`, `money_request`, `money_sent`, `shared_product`
    /// or `cart_product`. For anything but `text`, `preview` is only a fallback
    /// description, so switch on this.
    #[schema(example = "text")]
    pub kind: String,
    /// The message text, cut to 120 characters with an ellipsis when longer.
    #[schema(example = "Are you still selling the Ankara fabric?")]
    pub preview: String,
    #[schema(example = "2026-09-30T12:00:00+00:00")]
    pub created_at: String,
    /// This message's own delivery state: `sent`, `delivered` or `read`.
    /// An older message's receipt never changes it.
    #[schema(example = "delivered")]
    pub status: String,
}

/// The store a conversation is with.
#[derive(Debug, Serialize, ToSchema)]
pub struct ConversationStoreResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    #[schema(example = "Ada Fabrics")]
    pub name: String,
    /// Always `null` for now: stores have no image in this API yet.
    pub image_url: Option<String>,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub owner_user_id: String,
}

/// One row of the caller's chat list.
#[derive(Debug, Serialize, ToSchema)]
pub struct ConversationSummaryResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    /// `direct` or `group`.
    #[schema(example = "direct")]
    pub kind: String,
    /// `group`, `store` (a direct conversation about a store) or `personal`
    /// (a direct conversation between two people).
    #[schema(example = "store")]
    pub conversation_type: String,
    #[schema(example = "Weekend trip")]
    pub name: Option<String>,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub creator_id: String,
    #[schema(example = "2026-08-05T12:00:00Z")]
    pub created_at: String,
    #[schema(example = "2026-09-30T12:00:00+00:00")]
    pub updated_at: String,
    /// The newest message's time, else the creation time. The list is ordered
    /// by this, newest first.
    #[schema(example = "2026-09-30T12:00:00+00:00")]
    pub last_activity_at: String,
    /// How many people are in the conversation.
    #[schema(example = 2)]
    pub participant_count: u32,
    /// The other person, for a direct conversation. `null` for a group.
    pub other_participant: Option<ConversationPersonResponse>,
    /// The people in a group conversation, earliest joined first, up to 20.
    /// Empty for a direct conversation (use `other_participant`).
    /// `participant_count` is the real total; fetch
    /// `GET /v1/messaging/conversations/{id}` for everyone.
    pub participants: Vec<ConversationPersonResponse>,
    /// The newest undeleted message, `null` for an empty conversation.
    pub last_message: Option<ConversationLastMessageResponse>,
    /// Messages from other people the caller has not read yet.
    #[schema(example = 3)]
    pub unread_count: u32,
    /// The store this conversation is with, `null` if it has none.
    pub store: Option<ConversationStoreResponse>,
    /// The store team member handling the conversation, `null` if unassigned.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub assigned_to: Option<String>,
}

/// How long a `preview` may be, in characters.
const PREVIEW_CHARS: usize = 120;

fn preview_of(body: &str) -> String {
    let mut chars = body.chars();
    let head: String = chars.by_ref().take(PREVIEW_CHARS).collect();
    if chars.next().is_some() {
        format!("{}\u{2026}", head.trim_end())
    } else {
        head
    }
}

impl ConversationSummaryResponse {
    /// Build a chat-list row, turning the other participant's image id into a
    /// URL with `images`.
    pub fn from_summary(s: ConversationSummary, images: &ImageUrls) -> Self {
        let last_activity_at = s.last_activity_at();
        let conversation_type = match (s.conversation.kind, s.store.is_some()) {
            (ConversationKind::Group, _) => "group",
            (ConversationKind::Direct, true) => "store",
            (ConversationKind::Direct, false) => "personal",
        };
        Self {
            id: s.conversation.id.to_string(),
            kind: s.conversation.kind.as_str().to_string(),
            conversation_type: conversation_type.to_string(),
            name: s.conversation.name.map(|n| n.as_str().to_string()),
            creator_id: s.conversation.creator_id.to_string(),
            created_at: s.conversation.created_at.to_rfc3339(),
            updated_at: s.conversation.updated_at.to_rfc3339(),
            last_activity_at: last_activity_at.to_rfc3339(),
            participant_count: s.participant_count,
            other_participant: s
                .other_participant
                .map(|p| ConversationPersonResponse::from_person(p, images)),
            participants: s
                .participants
                .into_iter()
                .map(|p| ConversationPersonResponse::from_person(p, images))
                .collect(),
            last_message: s.last_message.map(|m| ConversationLastMessageResponse {
                id: m.id.to_string(),
                sender_id: m.sender_id.to_string(),
                kind: m.kind.as_str().to_string(),
                preview: preview_of(&m.body),
                created_at: m.created_at.to_rfc3339(),
                status: m.status.as_str().to_string(),
            }),
            unread_count: s.unread_count,
            store: s.store.map(|st| ConversationStoreResponse {
                id: st.id.to_string(),
                name: st.name,
                image_url: None,
                owner_user_id: st.owner_user_id.to_string(),
            }),
            assigned_to: s.assigned_to.map(|u| u.to_string()),
        }
    }
}

/// The caller's chat list.
#[derive(Debug, Serialize, ToSchema)]
pub struct ConversationSummaryListResponse {
    pub conversations: Vec<ConversationSummaryResponse>,
}

/// LiveKit access for a conversation's stable room.
#[derive(Debug, Serialize, ToSchema)]
pub struct ConversationRoomAccessResponse {
    pub room_name: String,
    pub token: String,
    pub server_url: String,
}

impl From<ConversationRoomAccess> for ConversationRoomAccessResponse {
    fn from(access: ConversationRoomAccess) -> Self {
        Self {
            room_name: access.room_name,
            token: access.token,
            server_url: access.server_url,
        }
    }
}

/// Keyset page controls for eligible broadcast recipients.
#[derive(Debug, Deserialize, IntoParams, ToSchema)]
pub struct BroadcastRecipientsQuery {
    pub before: Option<String>,
    #[schema(default = 50, minimum = 1, maximum = 100)]
    pub limit: Option<u32>,
}

/// One mutually engaged customer eligible for private broadcast delivery.
#[derive(Debug, Serialize, ToSchema)]
pub struct BroadcastRecipientResponse {
    pub user_id: String,
    pub conversation_id: String,
}

impl From<BroadcastRecipient> for BroadcastRecipientResponse {
    fn from(recipient: BroadcastRecipient) -> Self {
        Self {
            user_id: recipient.user_id.to_string(),
            conversation_id: recipient.conversation_id.to_string(),
        }
    }
}

/// One page of mutually engaged customers.
#[derive(Debug, Serialize, ToSchema)]
pub struct BroadcastRecipientsResponse {
    pub recipients: Vec<BroadcastRecipientResponse>,
    pub next_before: Option<String>,
}

/// A private store broadcast request.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct SendBroadcastRequest {
    #[validate(length(min = 1, max = 50))]
    pub recipient_ids: Vec<String>,
    #[validate(length(min = 1, max = 4096))]
    pub body: String,
}

/// One private delivery created by a broadcast.
#[derive(Debug, Serialize, ToSchema)]
pub struct BroadcastDeliveryResponse {
    pub recipient_id: String,
    pub conversation_id: String,
    pub message_id: String,
}

/// Stable result returned for both first send and replay.
#[derive(Debug, Serialize, ToSchema)]
pub struct BroadcastReceiptResponse {
    pub store_id: String,
    pub deliveries: Vec<BroadcastDeliveryResponse>,
}

impl From<BroadcastReceipt> for BroadcastReceiptResponse {
    fn from(receipt: BroadcastReceipt) -> Self {
        Self {
            store_id: receipt.store_id.to_string(),
            deliveries: receipt
                .deliveries
                .into_iter()
                .map(|delivery| BroadcastDeliveryResponse {
                    recipient_id: delivery.recipient_id.to_string(),
                    conversation_id: delivery.conversation_id.to_string(),
                    message_id: delivery.message_id.to_string(),
                })
                .collect(),
        }
    }
}

pub fn to_list_broadcast_recipients_command(
    query: BroadcastRecipientsQuery,
    store_id: StoreId,
    actor_id: UserId,
) -> Result<ListBroadcastRecipientsCommand, ApiError> {
    let before = query
        .before
        .as_deref()
        .map(|raw| parse_uuid_field("before", raw).map(UserId::from_uuid))
        .transpose()?;
    Ok(ListBroadcastRecipientsCommand {
        store_id,
        actor_id,
        before,
        limit: query.limit.unwrap_or(50).clamp(1, 100),
    })
}

pub fn to_send_broadcast_command(
    request: SendBroadcastRequest,
    store_id: StoreId,
    actor_id: UserId,
    idempotency_key: IdempotencyKey,
) -> Result<SendBroadcastCommand, ApiError> {
    let recipient_ids = request
        .recipient_ids
        .iter()
        .map(|raw| parse_uuid_field("recipient_ids", raw).map(UserId::from_uuid))
        .collect::<Result<Vec<_>, _>>()?;
    let mut canonical_recipients: Vec<String> =
        recipient_ids.iter().map(ToString::to_string).collect();
    canonical_recipients.sort_unstable();
    canonical_recipients.dedup();
    let fingerprint = RequestFingerprint::new(
        serde_json::json!({
            "store_id": store_id.to_string(),
            "recipient_ids": canonical_recipients,
            "body": &request.body,
        })
        .to_string(),
    );
    Ok(SendBroadcastCommand {
        actor_id,
        store_id,
        recipient_ids,
        body: request.body,
        idempotency_key,
        fingerprint,
    })
}

/// Creates a pending request for another conversation participant to pay.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct RequestMoneyRequest {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub payer_id: String,
    /// Decimal string; JSON numbers are intentionally rejected.
    #[schema(example = "1250.50")]
    pub amount: String,
    #[schema(example = "NGN")]
    pub currency: String,
    #[validate(length(max = 4096))]
    pub note: Option<String>,
}

/// Stable result returned for both creation and an exact idempotent replay.
#[derive(Debug, Serialize, ToSchema)]
pub struct RequestMoneyResponse {
    pub payment_request_id: String,
    pub message_id: String,
    pub payer_id: String,
    pub amount: String,
    pub currency: String,
    pub status: String,
    pub note: Option<String>,
    pub created_at: String,
}

impl From<RequestMoneyReceipt> for RequestMoneyResponse {
    fn from(receipt: RequestMoneyReceipt) -> Self {
        Self {
            payment_request_id: receipt.request.id.to_string(),
            message_id: receipt.message.id.to_string(),
            payer_id: receipt.request.payer_id.to_string(),
            amount: render_chat_money(receipt.request.amount),
            currency: receipt.request.amount.currency().code().to_string(),
            status: receipt.request.status.as_str().to_string(),
            note: receipt.note,
            created_at: receipt
                .request
                .created_at
                .to_rfc3339_opts(chrono::SecondsFormat::Micros, true),
        }
    }
}

/// Wraps a successfully created or replayed money request — **201 Created**.
pub struct RequestMoneyCreated(pub RequestMoneyResponse);

impl Responder for RequestMoneyCreated {
    type Body = BoxBody;

    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Created().json(self.0)
    }
}

fn render_chat_money(money: Money) -> String {
    let places = money.currency().minor_units().ilog10() as usize;
    format!("{:.*}", places, money.amount())
}

fn render_catalog_money(money: Money) -> String {
    let amount = money.amount().normalize();
    let places = (money.currency().minor_units().ilog10() as usize).max(amount.scale() as usize);
    format!("{:.*}", places, amount)
}

fn parse_chat_money(amount: &str, currency: &str) -> Result<Money, ApiError> {
    let currency = Currency::from_str(currency.trim()).map_err(|_| {
        ApiError::validation(vec![FieldError {
            field: "currency".to_string(),
            message: "must be a supported ISO 4217 code, such as NGN".to_string(),
        }])
    })?;
    let amount = Decimal::from_str(amount.trim()).map_err(|_| {
        ApiError::validation(vec![FieldError {
            field: "amount".to_string(),
            message: "must be a decimal string, such as \"1250.50\"".to_string(),
        }])
    })?;
    if amount <= Decimal::ZERO {
        return Err(ApiError::validation(vec![FieldError {
            field: "amount".to_string(),
            message: "must be greater than zero".to_string(),
        }]));
    }
    Money::new(amount, currency).map_err(|_| {
        ApiError::validation(vec![FieldError {
            field: "amount".to_string(),
            message: "not a valid amount".to_string(),
        }])
    })
}

pub fn to_request_money_command(
    request: RequestMoneyRequest,
    conversation_id: ConversationId,
    actor_id: UserId,
    idempotency_key: IdempotencyKey,
) -> Result<RequestMoneyCommand, ApiError> {
    let payer_id = UserId::from_uuid(parse_uuid_field("payer_id", &request.payer_id)?);
    let amount = parse_chat_money(&request.amount, &request.currency)?;
    let note = request
        .note
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let fingerprint = RequestFingerprint::new(
        serde_json::json!({
            "conversation_id": conversation_id.to_string(),
            "payer_id": payer_id.to_string(),
            "amount": render_chat_money(amount),
            "currency": amount.currency().code(),
            "note": &note,
        })
        .to_string(),
    );
    Ok(RequestMoneyCommand {
        actor_id,
        conversation_id,
        payer_id,
        amount,
        note,
        idempotency_key,
        fingerprint,
    })
}

/// Moves wallet funds to another participant and queues a timeline message.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct ChatTransferRequest {
    #[validate(length(min = 1, message = "is required"))]
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub recipient_id: String,
    /// Decimal string; JSON numbers are intentionally rejected.
    #[validate(length(min = 1, message = "is required"))]
    #[schema(example = "1250.50")]
    pub amount: String,
    #[validate(length(equal = 3, message = "must be a three-letter ISO 4217 code"))]
    #[schema(example = "NGN")]
    pub currency: String,
    #[validate(length(max = 4096))]
    pub note: Option<String>,
}

/// Stable acceptance returned for both execution and exact replay.
#[derive(Debug, Serialize, ToSchema)]
pub struct ChatTransferAccepted {
    pub transaction_id: String,
    pub recipient_id: String,
    pub amount: String,
    pub currency: String,
    /// `queued` means the ledger committed and the durable timeline worker owns delivery.
    pub message_status: String,
}

impl From<kudicall_app::wallet::transfer_funds::TransferReceipt> for ChatTransferAccepted {
    fn from(receipt: kudicall_app::wallet::transfer_funds::TransferReceipt) -> Self {
        Self {
            transaction_id: receipt.transaction_id.to_string(),
            recipient_id: receipt.recipient.to_string(),
            amount: render_chat_money(receipt.amount),
            currency: receipt.amount.currency().code().to_string(),
            message_status: "queued".to_string(),
        }
    }
}

impl Responder for ChatTransferAccepted {
    type Body = BoxBody;

    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Accepted().json(self)
    }
}

pub fn to_chat_transfer_command(
    request: ChatTransferRequest,
    conversation_id: ConversationId,
    actor_id: UserId,
    idempotency_key: IdempotencyKey,
) -> Result<TransferMoneyCommand, ApiError> {
    let recipient_id = UserId::from_uuid(parse_uuid_field("recipient_id", &request.recipient_id)?);
    let amount = parse_chat_money(&request.amount, &request.currency)?;
    let note = request
        .note
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned);
    let fingerprint = RequestFingerprint::new(
        serde_json::json!({
            "conversation_id": conversation_id.to_string(),
            "recipient_id": recipient_id.to_string(),
            "amount": render_chat_money(amount),
            "currency": amount.currency().code(),
            "note": &note,
        })
        .to_string(),
    );
    Ok(TransferMoneyCommand {
        actor_id,
        conversation_id,
        recipient_id,
        amount,
        note,
        idempotency_key,
        fingerprint,
    })
}

/// Add a registered user to an existing group conversation.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct AddParticipantRequest {
    /// The user to add.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub user_id: String,
}

/// A new plain-text message.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct SendMessageRequest {
    /// The message text. 1..=4096 characters.
    #[validate(length(min = 1, max = 4096))]
    #[schema(example = "Are we still on for Saturday?")]
    pub body: String,
}

/// A confirmed media object to send as audio or a file.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct SendAttachmentRequest {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub media_id: String,
    #[validate(length(max = 255))]
    #[schema(example = "invoice.pdf")]
    pub display_name: Option<String>,
    #[schema(example = 42000)]
    pub duration_ms: Option<u32>,
    /// Message being replied to. Must be visible to the sender and in this
    /// conversation.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub reply_to_message_id: Option<String>,
    /// Optional caption for a file. Not allowed on audio. At most 1024
    /// characters; blank is treated as no caption.
    #[validate(length(max = 1024))]
    #[schema(example = "Q3 invoice")]
    pub caption: Option<String>,
    /// Bar heights the app draws for a voice note: 1 to 128 samples, each 0
    /// to 255. Audio only; rejected on files.
    #[validate(length(min = 1, max = 128))]
    #[schema(example = json!([12, 40, 88, 130, 200, 90, 30]))]
    pub waveform: Option<Vec<u8>>,
}

/// A confirmed image media object to send as an image message.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct SendImageRequest {
    /// A ready media object of kind image, owned by the sender.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub media_id: String,
    /// Optional caption. At most 1024 characters; blank is treated as no
    /// caption.
    #[validate(length(max = 1024))]
    #[schema(example = "Lagos at dusk")]
    pub caption: Option<String>,
    /// Image width in pixels, 1 to 16384. Send together with `height`, or
    /// neither. Client-reported and used for layout only.
    #[schema(example = 1080)]
    pub width: Option<u32>,
    /// Image height in pixels, 1 to 16384. Send together with `width`, or
    /// neither.
    #[schema(example = 1350)]
    pub height: Option<u32>,
    /// Message being replied to. Must be visible to the sender and in this
    /// conversation.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub reply_to_message_id: Option<String>,
}

/// Text for a reply to an existing message.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct ReplyMessageRequest {
    #[validate(length(min = 1, max = 4096))]
    #[schema(example = "Yes, that works for me")]
    pub body: String,
}

/// Existing destination conversations for forwarding a message.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct ForwardMessageRequest {
    #[validate(length(min = 1, max = 10))]
    pub destination_conversation_ids: Vec<String>,
}

/// Advances the caller's read cursor through a visible message.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct MarkReadRequest {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub through_message_id: String,
}

/// Ephemeral typing state.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct TypingRequest {
    pub is_typing: bool,
}

/// A bounded reaction string.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct ReactionRequest {
    #[validate(length(min = 1, max = 32))]
    #[schema(example = "👍🏽")]
    pub reaction: String,
}

/// Replacement body for an eligible text or reply message.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct EditMessageRequest {
    #[validate(length(min = 1, max = 4096))]
    pub body: String,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ReadStateResponse {
    pub conversation_id: String,
    pub user_id: String,
    pub through_message_id: String,
    pub read_at: String,
}

impl From<ConversationReadState> for ReadStateResponse {
    fn from(state: ConversationReadState) -> Self {
        Self {
            conversation_id: state.conversation_id.to_string(),
            user_id: state.user_id.to_string(),
            through_message_id: state.last_read_message_id.to_string(),
            read_at: state.read_at.to_rfc3339(),
        }
    }
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ReactionSummaryResponse {
    pub reaction: String,
    pub count: u32,
    pub reacted_by_caller: bool,
}

#[derive(Debug, Serialize, ToSchema)]
pub struct ReactionListResponse {
    pub reactions: Vec<ReactionSummaryResponse>,
}

pub fn summarize_reactions(
    reactions: Vec<MessageReaction>,
    actor_id: UserId,
) -> ReactionListResponse {
    let mut grouped = std::collections::BTreeMap::<String, (u32, bool)>::new();
    for item in reactions {
        let entry = grouped
            .entry(item.reaction.as_str().to_string())
            .or_default();
        entry.0 += 1;
        entry.1 |= item.user_id == actor_id;
    }
    ReactionListResponse {
        reactions: grouped
            .into_iter()
            .map(
                |(reaction, (count, reacted_by_caller))| ReactionSummaryResponse {
                    reaction,
                    count,
                    reacted_by_caller,
                },
            )
            .collect(),
    }
}

/// Typed content for a single chronological message.
#[derive(Debug, Serialize, ToSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum MessageContentResponse {
    /// Plain text.
    Text { body: String },
    /// A confirmed audio attachment.
    Audio {
        media_id: String,
        url: String,
        mime_type: String,
        display_name: Option<String>,
        duration_ms: Option<u32>,
        /// Bar heights for the voice note, when the sender supplied them.
        waveform: Option<Vec<u8>>,
    },
    /// A confirmed file attachment.
    File {
        media_id: String,
        url: String,
        mime_type: String,
        display_name: Option<String>,
        /// Optional caption sent with the file.
        caption: Option<String>,
    },
    /// A confirmed image with an optional caption and client-reported size.
    Image {
        media_id: String,
        url: String,
        mime_type: String,
        /// Optional caption sent with the image.
        caption: Option<String>,
        /// Width in pixels, when the sender reported a size.
        width: Option<u32>,
        /// Height in pixels, when the sender reported a size.
        height: Option<u32>,
    },
    /// A pending request for the other participant to send money.
    MoneyRequest {
        payment_request_id: String,
        amount: String,
        currency: String,
        status: String,
        note: Option<String>,
    },
    /// A completed ledger-backed transfer represented in chat.
    MoneySent {
        transaction_id: String,
        amount: String,
        currency: String,
        note: Option<String>,
    },
    /// A retained catalog or cart snapshot, derived by the server.
    ProductCard {
        kind: String,
        product_id: String,
        store_id: String,
        product_name: String,
        description: Option<String>,
        unit_price: String,
        currency: String,
        image_url: Option<String>,
        quantity: u32,
        status: String,
    },
    /// A soft-deleted message. Retained content is never serialized.
    Deleted,
}

/// A single typed message envelope.
#[derive(Debug, Serialize, ToSchema)]
pub struct MessageResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub conversation_id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub sender_id: String,
    pub content: MessageContentResponse,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub reply_to_message_id: Option<String>,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub forwarded_from_message_id: Option<String>,
    /// True when this message was forwarded from another message.
    #[schema(example = false)]
    pub is_forwarded: bool,
    #[schema(example = "2026-08-05T12:01:00Z")]
    pub edited_at: Option<String>,
    #[schema(example = "2026-08-05T12:02:00Z")]
    pub deleted_at: Option<String>,
    #[schema(example = "2026-08-05T12:00:00Z")]
    pub created_at: String,
    /// When the recipient's device confirmed it stored the message. Null until
    /// then, always null in group conversations. Describes the receiving
    /// account, not the requester.
    #[schema(example = "2026-08-05T12:00:02Z")]
    pub delivered_at: Option<String>,
    /// When the recipient read through the message. Null until then. Read
    /// implies delivered, so this is never set while `delivered_at` is null.
    #[schema(example = "2026-08-05T12:00:10Z")]
    pub read_at: Option<String>,
}

/// The attachment row and media projection a rich message must carry. A
/// missing half means the row was stored inconsistently, which is our bug and
/// a 500 rather than something the client did.
fn attachment_parts(
    message_id: MessageId,
    attachment: Option<kudicall_domain::messaging::MessageAttachment>,
    media: Option<kudicall_domain::messaging::MessageMediaDetail>,
) -> Result<
    (
        kudicall_domain::messaging::MessageAttachment,
        kudicall_domain::messaging::MessageMediaDetail,
    ),
    ApiError,
> {
    let attachment = attachment.ok_or_else(|| {
        tracing::error!(message_id = %message_id, "rich message is missing attachment");
        ApiError::internal()
    })?;
    let media = media.ok_or_else(|| {
        tracing::error!(message_id = %message_id, "rich message is missing media projection");
        ApiError::internal()
    })?;
    Ok((attachment, media))
}

impl TryFrom<MessageDetail> for MessageResponse {
    type Error = ApiError;

    fn try_from(detail: MessageDetail) -> Result<Self, Self::Error> {
        let message = detail.message;
        let attachment = detail.attachment;
        let media = detail.media;
        let payment_request = detail.payment_request;
        let money_sent = detail.money_sent;
        let content = if message.deleted_at.is_some() {
            MessageContentResponse::Deleted
        } else {
            match message.kind {
                MessageKind::Text => MessageContentResponse::Text {
                    body: message.body.as_str().to_string(),
                },
                MessageKind::Audio => {
                    let (attachment, media) = attachment_parts(message.id, attachment, media)?;
                    MessageContentResponse::Audio {
                        media_id: attachment.media_id.to_string(),
                        url: media.url,
                        mime_type: media.mime_type,
                        display_name: attachment.display_name,
                        duration_ms: attachment.audio_duration_ms,
                        waveform: attachment.waveform.map(|w| w.samples().to_vec()),
                    }
                }
                MessageKind::File => {
                    let (attachment, media) = attachment_parts(message.id, attachment, media)?;
                    MessageContentResponse::File {
                        media_id: attachment.media_id.to_string(),
                        url: media.url,
                        mime_type: media.mime_type,
                        display_name: attachment.display_name,
                        caption: attachment.caption,
                    }
                }
                MessageKind::Image => {
                    let (attachment, media) = attachment_parts(message.id, attachment, media)?;
                    MessageContentResponse::Image {
                        media_id: attachment.media_id.to_string(),
                        url: media.url,
                        mime_type: media.mime_type,
                        caption: attachment.caption,
                        width: attachment.dimensions.map(|size| size.width()),
                        height: attachment.dimensions.map(|size| size.height()),
                    }
                }
                MessageKind::SharedProduct | MessageKind::CartProduct => {
                    let card = detail.product_card.ok_or_else(|| {
                        tracing::error!(message_id = %message.id, "product card is missing its canonical snapshot");
                        ApiError::internal()
                    })?;
                    MessageContentResponse::ProductCard {
                        kind: message.kind.as_str().to_string(),
                        product_id: card.product_id.to_string(),
                        store_id: card.store_id.to_string(),
                        product_name: card.product_name,
                        description: card.description,
                        unit_price: render_catalog_money(card.unit_price),
                        currency: card.unit_price.currency().code().to_string(),
                        image_url: card.image_url,
                        quantity: card.quantity,
                        status: card.status.as_str().to_string(),
                    }
                }
                MessageKind::MoneyRequest => {
                    let request = payment_request.ok_or_else(|| {
                        tracing::error!(message_id = %message.id, "money-request message is missing its request projection");
                        ApiError::internal()
                    })?;
                    MessageContentResponse::MoneyRequest {
                        payment_request_id: request.id.to_string(),
                        amount: render_chat_money(request.amount),
                        currency: request.amount.currency().code().to_string(),
                        status: request.status.as_str().to_string(),
                        note: request.note,
                    }
                }
                MessageKind::MoneySent => {
                    let transfer = money_sent.ok_or_else(|| {
                        tracing::error!(message_id = %message.id, "money-sent message is missing its ledger projection");
                        ApiError::internal()
                    })?;
                    MessageContentResponse::MoneySent {
                        transaction_id: transfer.transaction_id.to_string(),
                        amount: render_chat_money(transfer.amount),
                        currency: transfer.amount.currency().code().to_string(),
                        note: transfer.note,
                    }
                }
            }
        };

        Ok(Self {
            id: message.id.to_string(),
            conversation_id: message.conversation_id.to_string(),
            sender_id: message.sender_id.to_string(),
            content,
            reply_to_message_id: message.reply_to_message_id.map(|id| id.to_string()),
            forwarded_from_message_id: message.forwarded_from_message_id.map(|id| id.to_string()),
            is_forwarded: message.forwarded_from_message_id.is_some(),
            edited_at: message.edited_at.map(|at| at.to_rfc3339()),
            deleted_at: message.deleted_at.map(|at| at.to_rfc3339()),
            created_at: message.created_at.to_rfc3339(),
            delivered_at: detail.receipt.map(|r| r.delivered_at.to_rfc3339()),
            read_at: detail
                .receipt
                .and_then(|r| r.read_at)
                .map(|at| at.to_rfc3339()),
        })
    }
}

/// Wraps [`MessageResponse`] for the send endpoint only — **201 Created**.
pub struct MessageSent(pub MessageResponse);

impl Responder for MessageSent {
    type Body = BoxBody;

    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Created().json(self.0)
    }
}

/// Wraps a successful multi-destination forward — **201 Created**.
pub struct MessagesForwarded(pub ListMessagesResponse);

impl Responder for MessagesForwarded {
    type Body = BoxBody;

    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Created().json(self.0)
    }
}

/// Query parameters for listing a conversation's messages.
#[derive(Debug, Deserialize, ToSchema)]
pub struct ListMessagesQuery {
    /// Page size. Defaults to 50; the use case clamps any value above 100.
    pub limit: Option<u32>,
    /// The last message id of the previous page. Omit for the first page.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub before: Option<String>,
}

/// A page of a conversation's messages, newest-first.
#[derive(Debug, Serialize, ToSchema)]
pub struct ListMessagesResponse {
    pub messages: Vec<MessageResponse>,
}

/// The default page size when the caller omits `limit`.
const DEFAULT_PAGE_SIZE: u32 = 50;

/// The two shapes [`CreateConversationRequest`] can resolve to, dispatched
/// to the matching use case by the handler.
#[derive(Debug)]
pub enum CreateConversationCommand {
    /// A direct (1:1) conversation.
    Direct(CreateDirectConversationCommand),
    /// A group conversation.
    Group(CreateGroupConversationCommand),
}

/// Converts the create-conversation DTO into the matching use-case command,
/// given the caller's own id. Cross-field validated by hand — `kind`
/// decides which of `other_user_id` / `name`+`participant_ids` are required
/// and which must be absent.
pub fn to_create_conversation_command(
    req: CreateConversationRequest,
    actor_id: UserId,
) -> Result<CreateConversationCommand, ApiError> {
    match req.kind {
        ConversationKindDto::Direct => {
            if req.name.is_some() {
                return Err(ApiError::validation(vec![FieldError {
                    field: "name".to_string(),
                    message: "must be empty for a direct conversation".to_string(),
                }]));
            }
            if req.participant_ids.is_some() {
                return Err(ApiError::validation(vec![FieldError {
                    field: "participant_ids".to_string(),
                    message: "must be empty for a direct conversation".to_string(),
                }]));
            }
            let target = match (req.other_user_id, req.store_id) {
                (Some(_), Some(_)) => {
                    return Err(ApiError::validation(vec![FieldError {
                        field: "store_id".to_string(),
                        message: "give either other_user_id or store_id, not both".to_string(),
                    }]))
                }
                (Some(raw), None) => {
                    DirectTarget::User(UserId::from_uuid(parse_uuid_field("other_user_id", &raw)?))
                }
                (None, Some(raw)) => {
                    DirectTarget::Store(StoreId::from_uuid(parse_uuid_field("store_id", &raw)?))
                }
                (None, None) => {
                    return Err(ApiError::validation(vec![FieldError {
                        field: "other_user_id".to_string(),
                        message: "required for a direct conversation (or give store_id)"
                            .to_string(),
                    }]))
                }
            };
            Ok(CreateConversationCommand::Direct(
                CreateDirectConversationCommand { actor_id, target },
            ))
        }
        ConversationKindDto::Group => {
            if req.other_user_id.is_some() {
                return Err(ApiError::validation(vec![FieldError {
                    field: "other_user_id".to_string(),
                    message: "must be empty for a group conversation".to_string(),
                }]));
            }
            if req.store_id.is_some() {
                return Err(ApiError::validation(vec![FieldError {
                    field: "store_id".to_string(),
                    message: "must be empty for a group conversation".to_string(),
                }]));
            }
            let name = req.name.ok_or_else(|| {
                ApiError::validation(vec![FieldError {
                    field: "name".to_string(),
                    message: "required for a group conversation".to_string(),
                }])
            })?;
            let participant_ids_raw = req
                .participant_ids
                .filter(|ids| !ids.is_empty())
                .ok_or_else(|| {
                    ApiError::validation(vec![FieldError {
                        field: "participant_ids".to_string(),
                        message: "must contain at least one other user for a group conversation"
                            .to_string(),
                    }])
                })?;
            let mut participant_ids = Vec::with_capacity(participant_ids_raw.len());
            for raw in &participant_ids_raw {
                participant_ids.push(UserId::from_uuid(parse_uuid_field("participant_ids", raw)?));
            }
            Ok(CreateConversationCommand::Group(
                CreateGroupConversationCommand {
                    actor_id,
                    name,
                    participant_ids,
                },
            ))
        }
    }
}

/// Converts the add-participant DTO into the use-case command.
pub fn to_add_participant_command(
    req: AddParticipantRequest,
    conversation_id: ConversationId,
    actor_id: UserId,
) -> Result<AddParticipantCommand, ApiError> {
    let target_user_id = parse_uuid_field("user_id", &req.user_id)?;
    Ok(AddParticipantCommand {
        conversation_id,
        actor_id,
        target_user_id: UserId::from_uuid(target_user_id),
    })
}

/// Converts the send-message DTO into the use-case command.
pub fn to_send_message_command(
    req: SendMessageRequest,
    conversation_id: ConversationId,
    sender_id: UserId,
) -> SendMessageCommand {
    SendMessageCommand {
        conversation_id,
        sender_id,
        body: req.body,
    }
}

pub fn to_send_attachment_command(
    req: SendAttachmentRequest,
    conversation_id: ConversationId,
    actor_id: UserId,
    kind: MessageKind,
) -> Result<SendAttachmentCommand, ApiError> {
    Ok(SendAttachmentCommand {
        actor_id,
        conversation_id,
        media_id: MediaId::from_uuid(parse_uuid_field("media_id", &req.media_id)?),
        kind,
        display_name: req.display_name,
        duration_ms: req.duration_ms,
        reply_to_message_id: req
            .reply_to_message_id
            .as_deref()
            .map(|raw| parse_uuid_field("reply_to_message_id", raw))
            .transpose()?
            .map(MessageId::from_uuid),
        caption: req.caption,
        dimensions: None,
        waveform: req.waveform,
    })
}

/// Builds the send command for an image message. Width and height must come
/// together: half a size cannot reserve any layout space, so it is a 422.
pub fn to_send_image_command(
    req: SendImageRequest,
    conversation_id: ConversationId,
    actor_id: UserId,
) -> Result<SendAttachmentCommand, ApiError> {
    let dimensions = match (req.width, req.height) {
        (Some(width), Some(height)) => Some((width, height)),
        (None, None) => None,
        (Some(_), None) => {
            return Err(ApiError::validation(vec![FieldError {
                field: "height".to_string(),
                message: "is required when width is given".to_string(),
            }]))
        }
        (None, Some(_)) => {
            return Err(ApiError::validation(vec![FieldError {
                field: "width".to_string(),
                message: "is required when height is given".to_string(),
            }]))
        }
    };
    Ok(SendAttachmentCommand {
        actor_id,
        conversation_id,
        media_id: MediaId::from_uuid(parse_uuid_field("media_id", &req.media_id)?),
        kind: MessageKind::Image,
        display_name: None,
        duration_ms: None,
        reply_to_message_id: req
            .reply_to_message_id
            .as_deref()
            .map(|raw| parse_uuid_field("reply_to_message_id", raw))
            .transpose()?
            .map(MessageId::from_uuid),
        caption: req.caption,
        dimensions,
        waveform: None,
    })
}

pub fn to_reply_message_command(
    req: ReplyMessageRequest,
    conversation_id: ConversationId,
    source_message_id: MessageId,
    actor_id: UserId,
) -> ReplyToMessageCommand {
    ReplyToMessageCommand {
        actor_id,
        conversation_id,
        source_message_id,
        body: req.body,
    }
}

pub fn to_forward_message_command(
    req: ForwardMessageRequest,
    source_message_id: MessageId,
    actor_id: UserId,
) -> Result<ForwardMessageCommand, ApiError> {
    let destination_conversation_ids = req
        .destination_conversation_ids
        .iter()
        .map(|raw| parse_uuid_field("destination_conversation_ids", raw))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .map(ConversationId::from_uuid)
        .collect();
    Ok(ForwardMessageCommand {
        actor_id,
        source_message_id,
        destination_conversation_ids,
    })
}

pub fn to_mark_read_command(
    req: MarkReadRequest,
    conversation_id: ConversationId,
    actor_id: UserId,
) -> Result<AdvanceReadCommand, ApiError> {
    Ok(AdvanceReadCommand {
        actor_id,
        conversation_id,
        through_message_id: MessageId::from_uuid(parse_uuid_field(
            "through_message_id",
            &req.through_message_id,
        )?),
    })
}

pub fn to_typing_command(
    req: TypingRequest,
    conversation_id: ConversationId,
    actor_id: UserId,
) -> PublishTypingCommand {
    PublishTypingCommand {
        actor_id,
        conversation_id,
        is_typing: req.is_typing,
    }
}

pub fn to_reaction_command(
    req: ReactionRequest,
    message_id: MessageId,
    actor_id: UserId,
    add: bool,
) -> Result<ChangeReactionCommand, ApiError> {
    let reaction = Reaction::parse(&req.reaction).map_err(|_| {
        ApiError::validation(vec![FieldError {
            field: "reaction".to_string(),
            message: "must contain 1 to 8 characters and at most 32 UTF-8 bytes".to_string(),
        }])
    })?;
    Ok(ChangeReactionCommand {
        actor_id,
        message_id,
        change: if add {
            ReactionChange::Add(reaction)
        } else {
            ReactionChange::Remove(reaction)
        },
    })
}

pub fn to_edit_message_command(
    req: EditMessageRequest,
    message_id: MessageId,
    actor_id: UserId,
) -> EditMessageCommand {
    EditMessageCommand {
        actor_id,
        message_id,
        body: req.body,
    }
}

pub fn to_delete_message_command(message_id: MessageId, actor_id: UserId) -> DeleteMessageCommand {
    DeleteMessageCommand {
        actor_id,
        message_id,
    }
}

/// Converts the list-messages query into the use-case command. `limit`'s
/// default (50) lives here; the use case separately clamps the *maximum*
/// (100) — two different concerns, not collapsed into one clamp.
pub fn to_list_messages_command(
    query: ListMessagesQuery,
    conversation_id: ConversationId,
    actor_id: UserId,
) -> Result<ListMessagesCommand, ApiError> {
    let before = query
        .before
        .map(|raw| parse_uuid_field("before", &raw))
        .transpose()?
        .map(MessageId::from_uuid);
    Ok(ListMessagesCommand {
        conversation_id,
        actor_id,
        before,
        limit: query.limit.unwrap_or(DEFAULT_PAGE_SIZE),
    })
}

// ── Team chat routing ────────────────────────────────────────────────────

/// A chat assignment, current or historical.
#[derive(Debug, Serialize, ToSchema)]
pub struct ChatAssignmentResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub conversation_id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub store_id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub assigned_to: String,
    #[schema(example = "manual")]
    pub assignment_type: String,
    #[schema(example = "active")]
    pub status: String,
    #[schema(example = "2026-08-05T12:00:00Z")]
    pub assigned_at: String,
}

impl From<ChatAssignment> for ChatAssignmentResponse {
    fn from(a: ChatAssignment) -> Self {
        Self {
            conversation_id: a.conversation_id.to_string(),
            store_id: a.store_id.to_string(),
            assigned_to: a.assigned_to.to_string(),
            assignment_type: a.assignment_type.as_str().to_string(),
            status: a.status.as_str().to_string(),
            assigned_at: a.assigned_at.to_rfc3339(),
        }
    }
}

/// Assign a conversation to a store team member.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct AssignConversationRequest {
    /// The store this conversation belongs to.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub store_id: String,
    /// Who to assign it to.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub assign_to_user_id: String,
}

/// Converts the assign DTO into the use-case command.
pub fn to_assign_conversation_command(
    req: AssignConversationRequest,
    conversation_id: ConversationId,
    assigned_by: UserId,
) -> Result<AssignConversationCommand, ApiError> {
    Ok(AssignConversationCommand {
        conversation_id,
        store_id: StoreId::from_uuid(parse_uuid_field("store_id", &req.store_id)?),
        assign_to_user_id: UserId::from_uuid(parse_uuid_field(
            "assign_to_user_id",
            &req.assign_to_user_id,
        )?),
        assigned_by,
    })
}

/// Transfer a conversation's assignment to a different team member.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct TransferConversationRequest {
    /// Who to transfer it to.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub to_user_id: String,
    /// Why, for the assignment-history record.
    #[validate(length(min = 1, max = 500))]
    #[schema(example = "Original assignee is on leave")]
    pub reason: String,
}

/// Converts the transfer DTO into the use-case command.
pub fn to_transfer_conversation_command(
    req: TransferConversationRequest,
    conversation_id: ConversationId,
    requested_by: UserId,
) -> Result<TransferConversationCommand, ApiError> {
    Ok(TransferConversationCommand {
        conversation_id,
        to_user_id: UserId::from_uuid(parse_uuid_field("to_user_id", &req.to_user_id)?),
        requested_by,
        reason: req.reason,
    })
}

/// Converts the unassign path param into the use-case command.
pub fn to_unassign_conversation_command(
    conversation_id: ConversationId,
    requested_by: UserId,
) -> UnassignConversationCommand {
    UnassignConversationCommand {
        conversation_id,
        requested_by,
    }
}

/// Converts the resolve path param into the use-case command.
pub fn to_resolve_conversation_command(
    conversation_id: ConversationId,
    requested_by: UserId,
) -> ResolveConversationCommand {
    ResolveConversationCommand {
        conversation_id,
        requested_by,
    }
}

/// A simple `{ done: true }` acknowledgement, for actions with no natural
/// response payload. Mirrors `commerce::dto::RemoveTeamMemberResponse`.
#[derive(Debug, Serialize, ToSchema)]
pub struct DoneResponse {
    pub done: bool,
}

/// Query parameter carrying the store to scope a team-dashboard read to.
#[derive(Debug, Deserialize, ToSchema)]
pub struct StoreIdQuery {
    /// The store's id.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub store_id: String,
}

impl StoreIdQuery {
    /// Parse `store_id` into a [`StoreId`].
    pub fn store_id(&self) -> Result<StoreId, ApiError> {
        Ok(StoreId::from_uuid(parse_uuid_field(
            "store_id",
            &self.store_id,
        )?))
    }
}

/// A list of conversation ids — the unassigned queue or "my chats".
#[derive(Debug, Serialize, ToSchema)]
pub struct ConversationIdListResponse {
    pub conversation_ids: Vec<String>,
}

impl From<Vec<ConversationId>> for ConversationIdListResponse {
    fn from(ids: Vec<ConversationId>) -> Self {
        Self {
            conversation_ids: ids.into_iter().map(|id| id.to_string()).collect(),
        }
    }
}

/// One team member's chat workload, for the team dashboard.
#[derive(Debug, Serialize, ToSchema)]
pub struct TeamMemberWorkloadResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub user_id: String,
    #[schema(example = "Ada Okafor")]
    pub user_name: String,
    #[schema(example = 3)]
    pub active_chat_count: u32,
    pub is_online: bool,
    pub is_available_for_chats: bool,
}

impl From<TeamMemberWorkload> for TeamMemberWorkloadResponse {
    fn from(w: TeamMemberWorkload) -> Self {
        Self {
            user_id: w.user_id.to_string(),
            user_name: w.user_name,
            active_chat_count: w.active_chat_count,
            is_online: w.is_online,
            is_available_for_chats: w.is_available_for_chats,
        }
    }
}

/// A store's team workload dashboard.
#[derive(Debug, Serialize, ToSchema)]
pub struct TeamWorkloadResponse {
    pub members: Vec<TeamMemberWorkloadResponse>,
}

impl From<Vec<TeamMemberWorkload>> for TeamWorkloadResponse {
    fn from(members: Vec<TeamMemberWorkload>) -> Self {
        Self {
            members: members.into_iter().map(Into::into).collect(),
        }
    }
}

/// Set the caller's availability for new chat assignments in one store.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct UpdateChatAvailabilityRequest {
    /// The store to set availability in.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub store_id: String,
    /// Whether the caller is available for new chat assignments.
    pub is_available: bool,
}

// ── Location sharing ─────────────────────────────────────────────────────

/// Start sharing your live location with another user.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct StartLocationSharingRequest {
    /// Who to share your location with.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub recipient_id: String,
    /// The conversation to attach this session to, if any.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub conversation_id: Option<String>,
    /// How long the session should run before it stops accepting updates.
    /// Omit for no fixed expiry.
    #[validate(range(min = 1))]
    #[schema(example = 60)]
    pub duration_minutes: Option<i64>,
}

/// Converts the start-sharing DTO into the use-case command.
pub fn to_start_location_sharing_command(
    req: StartLocationSharingRequest,
    sharer_id: UserId,
) -> Result<StartLocationSharingCommand, ApiError> {
    Ok(StartLocationSharingCommand {
        sharer_id,
        recipient_id: UserId::from_uuid(parse_uuid_field("recipient_id", &req.recipient_id)?),
        conversation_id: req
            .conversation_id
            .as_deref()
            .map(|raw| parse_uuid_field("conversation_id", raw))
            .transpose()?
            .map(ConversationId::from_uuid),
        duration_minutes: req.duration_minutes,
    })
}

/// A location-sharing session, current or historical.
#[derive(Debug, Serialize, ToSchema)]
pub struct LocationSharingSessionResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub conversation_id: Option<String>,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub sharer_id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub recipient_id: String,
    #[schema(example = "active")]
    pub status: String,
    #[schema(example = "2026-09-09T12:00:00Z")]
    pub started_at: String,
    #[schema(example = "2026-09-09T13:00:00Z")]
    pub ended_at: Option<String>,
    #[schema(example = "2026-09-09T13:00:00Z")]
    pub expires_at: Option<String>,
}

impl From<LocationSharingSession> for LocationSharingSessionResponse {
    fn from(s: LocationSharingSession) -> Self {
        Self {
            id: s.id.to_string(),
            conversation_id: s.conversation_id.map(|id| id.to_string()),
            sharer_id: s.sharer_id.to_string(),
            recipient_id: s.recipient_id.to_string(),
            status: s.status.as_str().to_string(),
            started_at: s.started_at.to_rfc3339(),
            ended_at: s.ended_at.map(|t| t.to_rfc3339()),
            expires_at: s.expires_at.map(|t| t.to_rfc3339()),
        }
    }
}

/// A list of a user's currently active location-sharing sessions.
#[derive(Debug, Serialize, ToSchema)]
pub struct LocationSessionListResponse {
    pub sessions: Vec<LocationSharingSessionResponse>,
}

impl From<Vec<LocationSharingSession>> for LocationSessionListResponse {
    fn from(sessions: Vec<LocationSharingSession>) -> Self {
        Self {
            sessions: sessions.into_iter().map(Into::into).collect(),
        }
    }
}

/// Post a new coordinate to an active location-sharing session.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct SendLocationUpdateRequest {
    /// Degrees north (+) or south (-) of the equator.
    #[validate(range(min = -90.0, max = 90.0))]
    #[schema(example = 6.5244)]
    pub latitude: f64,
    /// Degrees east (+) or west (-) of the prime meridian.
    #[validate(range(min = -180.0, max = 180.0))]
    #[schema(example = 3.3792)]
    pub longitude: f64,
    /// GPS accuracy in meters, if the device reported one.
    #[schema(example = 10.0)]
    pub accuracy: Option<f64>,
    /// Direction of travel in degrees (0-360), if reported.
    #[schema(example = 180.0)]
    pub heading: Option<f64>,
    /// Speed of travel in meters per second, if reported.
    #[schema(example = 1.4)]
    pub speed: Option<f64>,
}

/// Converts the location-update DTO into the use-case command.
pub fn to_send_location_update_command(
    req: SendLocationUpdateRequest,
    session_id: LocationSharingSessionId,
    sharer_id: UserId,
) -> SendLocationUpdateCommand {
    SendLocationUpdateCommand {
        session_id,
        sharer_id,
        latitude: req.latitude,
        longitude: req.longitude,
        accuracy: req.accuracy,
        heading: req.heading,
        speed: req.speed,
    }
}

/// One posted location update.
#[derive(Debug, Serialize, ToSchema)]
pub struct LocationUpdateResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub session_id: String,
    #[schema(example = 6.5244)]
    pub latitude: f64,
    #[schema(example = 3.3792)]
    pub longitude: f64,
    #[schema(example = 10.0)]
    pub accuracy: Option<f64>,
    #[schema(example = 180.0)]
    pub heading: Option<f64>,
    #[schema(example = 1.4)]
    pub speed: Option<f64>,
    #[schema(example = "2026-09-09T12:00:05Z")]
    pub timestamp: String,
}

impl From<LocationUpdate> for LocationUpdateResponse {
    fn from(u: LocationUpdate) -> Self {
        Self {
            session_id: u.session_id.to_string(),
            latitude: u.coordinate.latitude,
            longitude: u.coordinate.longitude,
            accuracy: u.accuracy,
            heading: u.heading,
            speed: u.speed,
            timestamp: u.timestamp.to_rfc3339(),
        }
    }
}

/// A location-sharing session's posted coordinate trail.
#[derive(Debug, Serialize, ToSchema)]
pub struct LocationHistoryResponse {
    pub updates: Vec<LocationUpdateResponse>,
}

impl From<Vec<LocationUpdate>> for LocationHistoryResponse {
    fn from(updates: Vec<LocationUpdate>) -> Self {
        Self {
            updates: updates.into_iter().map(Into::into).collect(),
        }
    }
}

// ── Instant product/service offers ───────────────────────────────────────

/// Render a `Money` amount as a decimal string with the currency's natural
/// scale — mirrors `crates/api/src/user/commerce/dto.rs`'s private helper of
/// the same name; not exported, each module keeps its own.
fn render_amount(money: Money) -> String {
    let places = money.currency().minor_units().ilog10() as usize;
    format!("{:.*}", places, money.amount())
}

/// Parse a client-supplied price string into `Money` (always NGN this
/// slice, mirroring `commerce::dto::parse_price`).
fn parse_price(field: &'static str, raw: &str) -> Result<Money, ApiError> {
    let amount = Decimal::from_str(raw.trim()).map_err(|_| {
        ApiError::validation(vec![FieldError {
            field: field.to_string(),
            message: "must be a decimal amount".to_string(),
        }])
    })?;
    Money::new(amount, Currency::Ngn).map_err(|_| {
        ApiError::validation(vec![FieldError {
            field: field.to_string(),
            message: "not a valid amount".to_string(),
        }])
    })
}

/// Send a one-off product offer into a chat conversation, on behalf of a
/// store your team is a member of.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct SendInstantProductOfferRequest {
    /// The conversation to send it into. You must already be a participant.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub conversation_id: String,
    /// The store the offer is made on behalf of. You must be a member of
    /// its team.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub store_id: String,
    /// The offered product's name.
    #[validate(length(min = 1, max = 200))]
    #[schema(example = "Ankara fabric")]
    pub product_name: String,
    /// Optional longer description.
    #[schema(example = "6 yards, navy and gold")]
    pub description: Option<String>,
    /// The offered price, in naira. Maximum four decimal places.
    #[schema(example = "2500.00", value_type = String)]
    pub price: String,
    /// How long the offer stays open before it can no longer be responded
    /// to. Defaults to 24 hours.
    #[validate(range(min = 1))]
    #[schema(example = 24)]
    pub expires_in_hours: Option<i64>,
}

/// Converts the send-instant-product DTO into the use-case command.
pub fn to_send_instant_product_offer_command(
    req: SendInstantProductOfferRequest,
    sender_id: UserId,
) -> Result<SendInstantProductOfferCommand, ApiError> {
    Ok(SendInstantProductOfferCommand {
        sender_id,
        conversation_id: ConversationId::from_uuid(parse_uuid_field(
            "conversation_id",
            &req.conversation_id,
        )?),
        store_id: StoreId::from_uuid(parse_uuid_field("store_id", &req.store_id)?),
        product_name: req.product_name,
        description: req.description,
        price: parse_price("price", &req.price)?,
        expires_in_hours: req.expires_in_hours,
    })
}

/// An instant-product offer, sent, responded to, or converted.
#[derive(Debug, Serialize, ToSchema)]
pub struct InstantProductOfferResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub conversation_id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub store_id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub created_by_user_id: String,
    #[schema(example = "Ankara fabric")]
    pub product_name: String,
    pub description: Option<String>,
    #[schema(example = "2500.00", value_type = String)]
    pub price: String,
    #[schema(example = "pending")]
    pub status: String,
    #[schema(example = "2026-09-10T12:00:00Z")]
    pub responded_at: Option<String>,
    pub response_note: Option<String>,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub saved_product_id: Option<String>,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub order_id: Option<String>,
    #[schema(example = "2500.00", value_type = String)]
    pub conversion_value: Option<String>,
    #[schema(example = "2026-09-10T12:05:00Z")]
    pub converted_at: Option<String>,
    #[schema(example = "2026-09-11T12:00:00Z")]
    pub expires_at: String,
    #[schema(example = "2026-09-10T12:00:00Z")]
    pub created_at: String,
    #[schema(example = "2026-09-10T12:00:00Z")]
    pub updated_at: String,
}

impl From<InstantProductOffer> for InstantProductOfferResponse {
    fn from(o: InstantProductOffer) -> Self {
        Self {
            id: o.id.to_string(),
            conversation_id: o.conversation_id.to_string(),
            store_id: o.store_id.to_string(),
            created_by_user_id: o.created_by_user_id.to_string(),
            product_name: o.product_name,
            description: o.description,
            price: render_amount(o.price.money()),
            status: o.status.as_str().to_string(),
            responded_at: o.responded_at.map(|t| t.to_rfc3339()),
            response_note: o.response_note,
            saved_product_id: o.saved_product_id.map(|id| id.to_string()),
            order_id: o.order_id.map(|id| id.to_string()),
            conversion_value: o.conversion_value.map(render_amount),
            converted_at: o.converted_at.map(|t| t.to_rfc3339()),
            expires_at: o.expires_at.to_rfc3339(),
            created_at: o.created_at.to_rfc3339(),
            updated_at: o.updated_at.to_rfc3339(),
        }
    }
}

/// Accept or decline an instant-product offer.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct RespondToInstantProductOfferRequest {
    /// `accept` or `decline`.
    #[validate(custom(function = "validate_offer_action"))]
    #[schema(example = "accept")]
    pub action: String,
    /// An optional note left with the response.
    pub note: Option<String>,
}

fn validate_offer_action(action: &str) -> Result<(), validator::ValidationError> {
    if action == "accept" || action == "decline" {
        Ok(())
    } else {
        Err(validator::ValidationError::new("invalid_action"))
    }
}

/// Converts the respond-to-instant-product DTO into the use-case command.
pub fn to_respond_to_instant_product_offer_command(
    req: RespondToInstantProductOfferRequest,
    offer_id: InstantProductOfferId,
    responder_id: UserId,
) -> RespondToInstantProductOfferCommand {
    RespondToInstantProductOfferCommand {
        offer_id,
        responder_id,
        accept: req.action == "accept",
        note: req.note,
    }
}

/// The catalog product an instant-product offer was saved as.
#[derive(Debug, Serialize, ToSchema)]
pub struct ConvertedProductResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub product_id: String,
}

/// Record that an accepted instant-product offer led to a completed sale.
/// Bookkeeping only — no money moves here; the sale's own order/escrow flow
/// already recorded that.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct MarkInstantProductOfferConvertedRequest {
    /// The order the sale was recorded against.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub order_id: String,
    /// The sale amount, in naira.
    #[schema(example = "2500.00", value_type = String)]
    pub conversion_value: String,
}

/// Converts the mark-converted DTO into the use-case command.
pub fn to_mark_instant_product_offer_converted_command(
    req: MarkInstantProductOfferConvertedRequest,
    offer_id: InstantProductOfferId,
    actor_id: UserId,
) -> Result<MarkInstantProductOfferConvertedCommand, ApiError> {
    Ok(MarkInstantProductOfferConvertedCommand {
        offer_id,
        actor_id,
        order_id: kudicall_common::OrderId::from_uuid(parse_uuid_field("order_id", &req.order_id)?),
        conversion_value: parse_price("conversion_value", &req.conversion_value)?,
    })
}

/// Send a one-off service offer into a chat conversation, on behalf of a
/// store your team is a member of.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct SendInstantServiceOfferRequest {
    /// The conversation to send it into. You must already be a participant.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub conversation_id: String,
    /// The store the offer is made on behalf of. You must be a member of
    /// its team.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub store_id: String,
    /// The offered service's name.
    #[validate(length(min = 1, max = 200))]
    #[schema(example = "Hair styling")]
    pub service_name: String,
    /// Optional longer description.
    pub description: Option<String>,
    /// The offered price, in naira. Maximum four decimal places.
    #[schema(example = "3500.00", value_type = String)]
    pub price: String,
    /// How long the offer stays open before it can no longer be responded
    /// to. Defaults to 24 hours.
    #[validate(range(min = 1))]
    #[schema(example = 24)]
    pub expires_in_hours: Option<i64>,
}

/// Converts the send-instant-service DTO into the use-case command.
pub fn to_send_instant_service_offer_command(
    req: SendInstantServiceOfferRequest,
    sender_id: UserId,
) -> Result<SendInstantServiceOfferCommand, ApiError> {
    Ok(SendInstantServiceOfferCommand {
        sender_id,
        conversation_id: ConversationId::from_uuid(parse_uuid_field(
            "conversation_id",
            &req.conversation_id,
        )?),
        store_id: StoreId::from_uuid(parse_uuid_field("store_id", &req.store_id)?),
        service_name: req.service_name,
        description: req.description,
        price: parse_price("price", &req.price)?,
        expires_in_hours: req.expires_in_hours,
    })
}

/// An instant-service offer, sent or responded to.
#[derive(Debug, Serialize, ToSchema)]
pub struct InstantServiceOfferResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub conversation_id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub store_id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub created_by_user_id: String,
    #[schema(example = "Hair styling")]
    pub service_name: String,
    pub description: Option<String>,
    #[schema(example = "3500.00", value_type = String)]
    pub price: String,
    #[schema(example = "pending")]
    pub status: String,
    #[schema(example = "2026-09-10T12:00:00Z")]
    pub responded_at: Option<String>,
    pub response_note: Option<String>,
    #[schema(example = "2026-09-11T12:00:00Z")]
    pub expires_at: String,
    #[schema(example = "2026-09-10T12:00:00Z")]
    pub created_at: String,
    #[schema(example = "2026-09-10T12:00:00Z")]
    pub updated_at: String,
}

impl From<InstantServiceOffer> for InstantServiceOfferResponse {
    fn from(o: InstantServiceOffer) -> Self {
        Self {
            id: o.id.to_string(),
            conversation_id: o.conversation_id.to_string(),
            store_id: o.store_id.to_string(),
            created_by_user_id: o.created_by_user_id.to_string(),
            service_name: o.service_name,
            description: o.description,
            price: render_amount(o.price.money()),
            status: o.status.as_str().to_string(),
            responded_at: o.responded_at.map(|t| t.to_rfc3339()),
            response_note: o.response_note,
            expires_at: o.expires_at.to_rfc3339(),
            created_at: o.created_at.to_rfc3339(),
            updated_at: o.updated_at.to_rfc3339(),
        }
    }
}

/// Accept or decline an instant-service offer.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct RespondToInstantServiceOfferRequest {
    /// `accept` or `decline`.
    #[validate(custom(function = "validate_offer_action"))]
    #[schema(example = "accept")]
    pub action: String,
    /// An optional note left with the response.
    pub note: Option<String>,
}

/// Converts the respond-to-instant-service DTO into the use-case command.
pub fn to_respond_to_instant_service_offer_command(
    req: RespondToInstantServiceOfferRequest,
    offer_id: kudicall_common::InstantServiceOfferId,
    responder_id: UserId,
) -> RespondToInstantServiceOfferCommand {
    RespondToInstantServiceOfferCommand {
        offer_id,
        responder_id,
        accept: req.action == "accept",
        note: req.note,
    }
}

// ── Chat requests ─────────────────────────────────────────────────────────

/// Start (or append a message to) a keyword or store-category chat request,
/// broadcasting to candidate vendors.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct StartChatRequestRequest {
    /// The keyword to match. Provide exactly one of this and `category_id`.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub keyword_id: Option<String>,
    /// The store category to match.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub category_id: Option<String>,
    /// The first message to send.
    #[validate(length(min = 1, max = 4000))]
    #[schema(example = "Do you have this in blue?")]
    pub message_text: String,
}

/// Converts the start-chat-request DTO into the use-case command.
pub fn to_start_chat_request_command(
    req: StartChatRequestRequest,
    actor_id: UserId,
) -> Result<kudicall_app::messaging::start_chat_request::StartChatRequestCommand, ApiError> {
    Ok(
        kudicall_app::messaging::start_chat_request::StartChatRequestCommand {
            actor_id,
            keyword_id: req
                .keyword_id
                .as_deref()
                .map(|raw| parse_uuid_field("keyword_id", raw))
                .transpose()?
                .map(kudicall_common::KeywordId::from_uuid),
            category_id: req
                .category_id
                .as_deref()
                .map(|raw| parse_uuid_field("category_id", raw))
                .transpose()?
                .map(kudicall_common::StoreCategoryId::from_uuid),
            message_text: req.message_text,
        },
    )
}

/// A chat request, in any lifecycle state.
#[derive(Debug, Serialize, ToSchema)]
pub struct ChatRequestResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub user_id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub keyword_id: Option<String>,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub category_id: Option<String>,
    #[schema(example = "pending")]
    pub status: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub assigned_store_id: Option<String>,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub conversation_id: Option<String>,
    /// Which of the caller's stores this request targets. Present only
    /// when listing incoming requests for a vendor.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_store_id: Option<String>,
    #[schema(example = "2026-09-14T12:10:00Z")]
    pub expires_at: String,
    #[schema(example = "2026-09-14T12:00:00Z")]
    pub created_at: String,
    #[schema(example = "2026-09-14T12:00:00Z")]
    pub updated_at: String,
}

impl From<kudicall_domain::messaging::ChatRequest> for ChatRequestResponse {
    fn from(r: kudicall_domain::messaging::ChatRequest) -> Self {
        Self {
            id: r.id.to_string(),
            user_id: r.user_id.to_string(),
            keyword_id: r.keyword_id.map(|k| k.to_string()),
            category_id: r.category_id.map(|c| c.to_string()),
            status: r.status.as_str().to_string(),
            assigned_store_id: r.assigned_store_id.map(|id| id.to_string()),
            conversation_id: r.conversation_id.map(|id| id.to_string()),
            target_store_id: None,
            expires_at: r.expires_at.to_rfc3339(),
            created_at: r.created_at.to_rfc3339(),
            updated_at: r.updated_at.to_rfc3339(),
        }
    }
}

/// Wraps a [`ChatRequestResponse`] together with whether this call created a
/// new request or appended to an existing one.
#[derive(Debug, Serialize, ToSchema)]
pub struct StartChatRequestResponse {
    pub request: ChatRequestResponse,
    /// `true` if this call created a new request; `false` if it appended a
    /// message to the caller's existing active request for the same
    /// selector.
    pub is_new: bool,
}

impl From<kudicall_app::messaging::start_chat_request::StartChatRequestOutcome>
    for StartChatRequestResponse
{
    fn from(o: kudicall_app::messaging::start_chat_request::StartChatRequestOutcome) -> Self {
        Self {
            request: o.request.into(),
            is_new: o.is_new,
        }
    }
}

/// A page of chat requests.
#[derive(Debug, Serialize, ToSchema)]
pub struct ListChatRequestsResponse {
    pub requests: Vec<ChatRequestResponse>,
}

impl From<Vec<kudicall_domain::messaging::ChatRequest>> for ListChatRequestsResponse {
    fn from(requests: Vec<kudicall_domain::messaging::ChatRequest>) -> Self {
        Self {
            requests: requests.into_iter().map(Into::into).collect(),
        }
    }
}

impl From<Vec<(kudicall_domain::messaging::ChatRequest, StoreId)>> for ListChatRequestsResponse {
    fn from(rows: Vec<(kudicall_domain::messaging::ChatRequest, StoreId)>) -> Self {
        Self {
            requests: rows
                .into_iter()
                .map(|(request, target_store_id)| {
                    let mut dto: ChatRequestResponse = request.into();
                    dto.target_store_id = Some(target_store_id.to_string());
                    dto
                })
                .collect(),
        }
    }
}

/// A vendor accepts a chat request on behalf of one of their stores.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct AcceptChatRequestRequest {
    /// The store accepting. You must be a member of its team, and it must
    /// be one of this request's still-pending targets.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub store_id: String,
    /// The vendor's first reply, sent into the newly opened conversation.
    #[validate(length(min = 1, max = 4000))]
    #[schema(example = "Yes, we have it in blue!")]
    pub message_text: String,
}

/// Converts the accept-chat-request DTO into the use-case command.
pub fn to_accept_chat_request_command(
    req: AcceptChatRequestRequest,
    request_id: kudicall_common::ChatRequestId,
    vendor_user_id: UserId,
) -> Result<kudicall_app::messaging::accept_chat_request::AcceptChatRequestCommand, ApiError> {
    Ok(
        kudicall_app::messaging::accept_chat_request::AcceptChatRequestCommand {
            vendor_user_id,
            store_id: StoreId::from_uuid(parse_uuid_field("store_id", &req.store_id)?),
            request_id,
            message_text: req.message_text,
        },
    )
}

/// The conversation opened by accepting a chat request, and the vendor's
/// first message in it.
#[derive(Debug, Serialize, ToSchema)]
pub struct AcceptChatRequestResponse {
    pub request: ChatRequestResponse,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub conversation_id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub message_id: String,
}

impl From<kudicall_app::messaging::accept_chat_request::AcceptChatRequestOutcome>
    for AcceptChatRequestResponse
{
    fn from(o: kudicall_app::messaging::accept_chat_request::AcceptChatRequestOutcome) -> Self {
        Self {
            conversation_id: o.conversation.id.to_string(),
            message_id: o.message.id.to_string(),
            request: o.request.into(),
        }
    }
}

/// A vendor declines a chat request on behalf of one of their stores.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct DeclineChatRequestRequest {
    /// The store declining. You must be a member of its team.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub store_id: String,
}

/// Parses the store id out of a decline request.
pub fn to_decline_chat_request_store_id(
    req: &DeclineChatRequestRequest,
) -> Result<StoreId, ApiError> {
    Ok(StoreId::from_uuid(parse_uuid_field(
        "store_id",
        &req.store_id,
    )?))
}

/// A message on a chat request, before any vendor has accepted.
#[derive(Debug, Serialize, ToSchema)]
pub struct ChatRequestMessageResponse {
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub request_id: String,
    #[schema(example = "Do you have this in blue?")]
    pub message_text: String,
    #[schema(example = "2026-09-14T12:00:00Z")]
    pub created_at: String,
}

impl From<kudicall_domain::messaging::ChatRequestMessage> for ChatRequestMessageResponse {
    fn from(m: kudicall_domain::messaging::ChatRequestMessage) -> Self {
        Self {
            id: m.id.to_string(),
            request_id: m.request_id.to_string(),
            message_text: m.body.as_str().to_string(),
            created_at: m.created_at.to_rfc3339(),
        }
    }
}

/// A page of chat-request messages.
#[derive(Debug, Serialize, ToSchema)]
pub struct ListChatRequestMessagesResponse {
    pub messages: Vec<ChatRequestMessageResponse>,
}

impl From<Vec<kudicall_domain::messaging::ChatRequestMessage>> for ListChatRequestMessagesResponse {
    fn from(messages: Vec<kudicall_domain::messaging::ChatRequestMessage>) -> Self {
        Self {
            messages: messages.into_iter().map(Into::into).collect(),
        }
    }
}

/// Add a follow-up message to your own pending chat request.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct AddChatRequestMessageRequest {
    #[validate(length(min = 1, max = 4000))]
    #[schema(example = "Still looking, is anyone available?")]
    pub message_text: String,
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::ResponseError;
    use chrono::{TimeZone, Utc};
    use kudicall_domain::commerce::Price;
    use kudicall_domain::messaging::{Message, MessageBody};

    fn text_detail(deleted: bool) -> MessageDetail {
        let now = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let mut message = Message::new(
            MessageId::generate(),
            ConversationId::generate(),
            UserId::generate(),
            MessageBody::parse("retained text").unwrap(),
            now,
        );
        message.deleted_at = deleted.then_some(now);
        MessageDetail {
            message,
            attachment: None,
            media: None,
            payment_request: None,
            money_sent: None,
            product_card: None,
            receipt: None,
        }
    }

    fn attachment_request(reply_to_message_id: Option<String>) -> SendAttachmentRequest {
        SendAttachmentRequest {
            media_id: uuid::Uuid::new_v4().to_string(),
            display_name: None,
            duration_ms: None,
            reply_to_message_id,
            caption: None,
            waveform: None,
        }
    }

    fn image_request(width: Option<u32>, height: Option<u32>) -> SendImageRequest {
        SendImageRequest {
            media_id: uuid::Uuid::new_v4().to_string(),
            caption: Some("Lagos at dusk".to_string()),
            width,
            height,
            reply_to_message_id: None,
        }
    }

    fn attachment_detail(kind: MessageKind) -> MessageDetail {
        let mut detail = text_detail(false);
        detail.message.kind = kind;
        detail.attachment = Some(kudicall_domain::messaging::MessageAttachment {
            message_id: detail.message.id,
            media_id: MediaId::generate(),
            display_name: Some("name".to_string()),
            audio_duration_ms: Some(1200),
            caption: Some("A caption".to_string()),
            dimensions: Some(kudicall_domain::messaging::ImageDimensions::new(800, 600).unwrap()),
            waveform: Some(
                kudicall_domain::messaging::AudioWaveform::new(vec![5, 200, 90]).unwrap(),
            ),
        });
        detail.media = Some(kudicall_domain::messaging::MessageMediaDetail {
            url: "https://cdn.test/x".to_string(),
            mime_type: "image/png".to_string(),
        });
        detail
    }

    #[test]
    fn image_command_maps_caption_size_and_reply() {
        let target = uuid::Uuid::new_v4();
        let mut req = image_request(Some(800), Some(600));
        req.reply_to_message_id = Some(target.to_string());
        let command =
            to_send_image_command(req, ConversationId::generate(), UserId::generate()).unwrap();
        assert_eq!(command.kind, MessageKind::Image);
        assert_eq!(command.caption.as_deref(), Some("Lagos at dusk"));
        assert_eq!(command.dimensions, Some((800, 600)));
        assert_eq!(
            command.reply_to_message_id,
            Some(MessageId::from_uuid(target))
        );
    }

    #[test]
    fn image_command_allows_no_size_but_not_half_a_size() {
        let none = to_send_image_command(
            image_request(None, None),
            ConversationId::generate(),
            UserId::generate(),
        )
        .unwrap();
        assert_eq!(none.dimensions, None);
        for (w, h) in [(Some(800), None), (None, Some(600))] {
            let error = to_send_image_command(
                image_request(w, h),
                ConversationId::generate(),
                UserId::generate(),
            )
            .unwrap_err();
            assert_eq!(
                error.status_code(),
                actix_web::http::StatusCode::UNPROCESSABLE_ENTITY
            );
        }
    }

    #[test]
    fn image_content_serializes_caption_and_size() {
        let json = serde_json::to_value(
            MessageResponse::try_from(attachment_detail(MessageKind::Image)).unwrap(),
        )
        .unwrap();
        let content = &json["content"];
        assert_eq!(content["type"], "image");
        assert_eq!(content["url"], "https://cdn.test/x");
        assert_eq!(content["mime_type"], "image/png");
        assert_eq!(content["caption"], "A caption");
        assert_eq!(content["width"], 800);
        assert_eq!(content["height"], 600);
    }

    #[test]
    fn file_content_gains_caption_and_audio_content_is_unchanged() {
        let file = serde_json::to_value(
            MessageResponse::try_from(attachment_detail(MessageKind::File)).unwrap(),
        )
        .unwrap();
        assert_eq!(file["content"]["type"], "file");
        assert_eq!(file["content"]["caption"], "A caption");

        let audio = serde_json::to_value(
            MessageResponse::try_from(attachment_detail(MessageKind::Audio)).unwrap(),
        )
        .unwrap();
        let mut keys: Vec<_> = audio["content"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        keys.sort();
        assert_eq!(
            keys,
            [
                "display_name",
                "duration_ms",
                "media_id",
                "mime_type",
                "type",
                "url",
                "waveform"
            ]
        );
        assert_eq!(
            audio["content"]["waveform"],
            serde_json::json!([5, 200, 90])
        );
        assert!(file["content"].get("waveform").is_none());
    }

    #[test]
    fn attachment_command_maps_a_waveform() {
        let mut req = attachment_request(None);
        req.waveform = Some(vec![0, 128, 255]);
        let command = to_send_attachment_command(
            req,
            ConversationId::generate(),
            UserId::generate(),
            MessageKind::Audio,
        )
        .unwrap();
        assert_eq!(command.waveform, Some(vec![0, 128, 255]));
        let none = to_send_attachment_command(
            attachment_request(None),
            ConversationId::generate(),
            UserId::generate(),
            MessageKind::Audio,
        )
        .unwrap();
        assert_eq!(none.waveform, None);
    }

    #[test]
    fn attachment_command_carries_a_file_caption_but_no_dimensions() {
        let mut req = attachment_request(None);
        req.caption = Some("Q3 invoice".to_string());
        let command = to_send_attachment_command(
            req,
            ConversationId::generate(),
            UserId::generate(),
            MessageKind::File,
        )
        .unwrap();
        assert_eq!(command.caption.as_deref(), Some("Q3 invoice"));
        assert_eq!(command.dimensions, None);
    }

    #[test]
    fn attachment_command_maps_a_valid_reply_target() {
        let target = uuid::Uuid::new_v4();
        let command = to_send_attachment_command(
            attachment_request(Some(target.to_string())),
            ConversationId::generate(),
            UserId::generate(),
            MessageKind::Audio,
        )
        .unwrap();
        assert_eq!(
            command.reply_to_message_id,
            Some(MessageId::from_uuid(target))
        );
    }

    #[test]
    fn attachment_command_without_reply_target_is_unchanged() {
        let command = to_send_attachment_command(
            attachment_request(None),
            ConversationId::generate(),
            UserId::generate(),
            MessageKind::File,
        )
        .unwrap();
        assert_eq!(command.reply_to_message_id, None);
    }

    #[test]
    fn attachment_command_rejects_a_malformed_reply_target() {
        let error = to_send_attachment_command(
            attachment_request(Some("not-a-uuid".to_string())),
            ConversationId::generate(),
            UserId::generate(),
            MessageKind::Audio,
        )
        .unwrap_err();
        assert_eq!(
            error.status_code(),
            actix_web::http::StatusCode::UNPROCESSABLE_ENTITY
        );
    }

    #[test]
    fn is_forwarded_follows_the_forward_source() {
        let plain = MessageResponse::try_from(text_detail(false)).unwrap();
        assert!(!plain.is_forwarded);
        assert_eq!(serde_json::to_value(&plain).unwrap()["is_forwarded"], false);

        let mut detail = text_detail(false);
        detail.message.forwarded_from_message_id = Some(MessageId::generate());
        let forwarded = MessageResponse::try_from(detail).unwrap();
        assert!(forwarded.is_forwarded);
        assert_eq!(
            serde_json::to_value(&forwarded).unwrap()["is_forwarded"],
            true
        );
    }

    #[test]
    fn product_card_projection_preserves_precision_and_hides_deleted_content() {
        use kudicall_domain::messaging::{ProductCardDetail, ProductCardStatus};
        let mut detail = text_detail(false);
        detail.message.kind = MessageKind::CartProduct;
        detail.product_card = Some(ProductCardDetail {
            product_id: kudicall_common::ProductId::generate(),
            store_id: StoreId::generate(),
            product_name: "Catalog item".into(),
            description: None,
            unit_price: kudicall_common::Money::new(
                rust_decimal::dec!(12.3456),
                kudicall_common::Currency::Ngn,
            )
            .unwrap(),
            image_url: None,
            quantity: 3,
            status: ProductCardStatus::Removed,
        });
        let json =
            serde_json::to_value(MessageResponse::try_from(detail.clone()).unwrap()).unwrap();
        assert_eq!(json["content"]["type"], "product_card");
        assert_eq!(json["content"]["unit_price"], "12.3456");
        assert_eq!(json["content"]["quantity"], 3);
        assert_eq!(json["content"]["status"], "removed");
        detail.message.deleted_at = Some(detail.message.created_at);
        let json = serde_json::to_value(MessageResponse::try_from(detail).unwrap()).unwrap();
        assert_eq!(json["content"], serde_json::json!({"type":"deleted"}));
    }

    #[test]
    fn message_response_has_null_receipt_fields_before_confirmation() {
        let json =
            serde_json::to_value(MessageResponse::try_from(text_detail(false)).unwrap()).unwrap();
        assert!(json["delivered_at"].is_null());
        assert!(json["read_at"].is_null());
    }

    #[test]
    fn message_response_carries_receipt_timestamps() {
        use kudicall_domain::messaging::MessageReceipt;
        let mut detail = text_detail(false);
        let delivered = Utc.timestamp_opt(1_700_000_002, 0).unwrap();
        let read = Utc.timestamp_opt(1_700_000_010, 0).unwrap();
        detail.receipt = Some(MessageReceipt {
            delivered_at: delivered,
            read_at: Some(read),
        });
        let json = serde_json::to_value(MessageResponse::try_from(detail).unwrap()).unwrap();
        assert_eq!(json["delivered_at"], delivered.to_rfc3339());
        assert_eq!(json["read_at"], read.to_rfc3339());
    }

    #[test]
    fn text_message_response_uses_discriminated_content() {
        let response = MessageResponse::try_from(text_detail(false)).unwrap();
        let json = serde_json::to_value(response).unwrap();

        assert_eq!(json["content"]["type"], "text");
        assert_eq!(json["content"]["body"], "retained text");
    }

    #[test]
    fn deleted_message_response_never_serializes_retained_content() {
        let response = MessageResponse::try_from(text_detail(true)).unwrap();
        let json = serde_json::to_value(response).unwrap();

        assert_eq!(json["content"]["type"], "deleted");
        assert!(json["content"].get("body").is_none());
        assert!(json["deleted_at"].is_string());
    }

    fn direct_request(other_user_id: Option<String>) -> CreateConversationRequest {
        CreateConversationRequest {
            kind: ConversationKindDto::Direct,
            other_user_id,
            store_id: None,
            name: None,
            participant_ids: None,
        }
    }

    fn group_request(
        name: Option<String>,
        participant_ids: Option<Vec<String>>,
    ) -> CreateConversationRequest {
        CreateConversationRequest {
            kind: ConversationKindDto::Group,
            other_user_id: None,
            store_id: None,
            name,
            participant_ids,
        }
    }

    #[test]
    fn accepts_a_valid_direct_request() {
        let cmd = to_create_conversation_command(
            direct_request(Some(uuid::Uuid::new_v4().to_string())),
            UserId::generate(),
        )
        .unwrap();
        assert!(matches!(cmd, CreateConversationCommand::Direct(_)));
    }

    #[test]
    fn a_store_id_alone_makes_a_store_direct_request() {
        let store = uuid::Uuid::new_v4();
        let mut req = direct_request(None);
        req.store_id = Some(store.to_string());
        match to_create_conversation_command(req, UserId::generate()).unwrap() {
            CreateConversationCommand::Direct(cmd) => {
                assert_eq!(cmd.target, DirectTarget::Store(StoreId::from_uuid(store)));
            }
            _ => panic!("expected a direct command"),
        }
    }

    #[test]
    fn other_user_id_and_store_id_together_are_refused() {
        let mut req = direct_request(Some(uuid::Uuid::new_v4().to_string()));
        req.store_id = Some(uuid::Uuid::new_v4().to_string());
        let err = to_create_conversation_command(req, UserId::generate()).unwrap_err();
        assert_eq!(
            err.status_code(),
            actix_web::http::StatusCode::UNPROCESSABLE_ENTITY
        );
    }

    #[test]
    fn a_malformed_store_id_is_refused_and_a_group_takes_no_store_id() {
        let mut bad = direct_request(None);
        bad.store_id = Some("not-a-uuid".to_string());
        assert!(to_create_conversation_command(bad, UserId::generate()).is_err());

        let mut group = group_request(
            Some("Trip".to_string()),
            Some(vec![uuid::Uuid::new_v4().to_string()]),
        );
        group.store_id = Some(uuid::Uuid::new_v4().to_string());
        assert!(to_create_conversation_command(group, UserId::generate()).is_err());
    }

    #[test]
    fn the_conversation_response_carries_its_store_id() {
        let store = StoreId::generate();
        let (mut conversation, _) = Conversation::create_direct(
            kudicall_common::ConversationId::generate(),
            UserId::generate(),
            UserId::generate(),
            chrono::Utc::now(),
        )
        .unwrap();
        assert!(ConversationResponse::from(conversation.clone())
            .store_id
            .is_none());
        conversation.store_id = Some(store);
        let json = serde_json::to_value(ConversationResponse::from(conversation)).unwrap();
        assert_eq!(json["store_id"], store.to_string());
    }

    #[test]
    fn accepts_a_valid_group_request() {
        let cmd = to_create_conversation_command(
            group_request(
                Some("Trip".to_string()),
                Some(vec![uuid::Uuid::new_v4().to_string()]),
            ),
            UserId::generate(),
        )
        .unwrap();
        assert!(matches!(cmd, CreateConversationCommand::Group(_)));
    }

    #[test]
    fn rejects_direct_with_a_missing_other_user_id() {
        let err =
            to_create_conversation_command(direct_request(None), UserId::generate()).unwrap_err();
        assert_eq!(
            err.status_code(),
            actix_web::http::StatusCode::UNPROCESSABLE_ENTITY
        );
    }

    #[test]
    fn rejects_direct_with_a_participant_ids_present() {
        let mut req = direct_request(Some(uuid::Uuid::new_v4().to_string()));
        req.participant_ids = Some(vec![uuid::Uuid::new_v4().to_string()]);
        assert!(to_create_conversation_command(req, UserId::generate()).is_err());
    }

    #[test]
    fn rejects_group_with_a_missing_name() {
        assert!(to_create_conversation_command(
            group_request(None, Some(vec![uuid::Uuid::new_v4().to_string()])),
            UserId::generate()
        )
        .is_err());
    }

    #[test]
    fn rejects_group_with_an_empty_participant_ids() {
        assert!(to_create_conversation_command(
            group_request(Some("Trip".to_string()), Some(vec![])),
            UserId::generate()
        )
        .is_err());
    }

    #[test]
    fn rejects_group_with_other_user_id_present() {
        let mut req = group_request(
            Some("Trip".to_string()),
            Some(vec![uuid::Uuid::new_v4().to_string()]),
        );
        req.other_user_id = Some(uuid::Uuid::new_v4().to_string());
        assert!(to_create_conversation_command(req, UserId::generate()).is_err());
    }

    #[test]
    fn rejects_a_malformed_other_user_id() {
        assert!(to_create_conversation_command(
            direct_request(Some("not-a-uuid".to_string())),
            UserId::generate()
        )
        .is_err());
    }

    #[test]
    fn send_instant_product_offer_command_parses_valid_fields() {
        let cmd = to_send_instant_product_offer_command(
            SendInstantProductOfferRequest {
                conversation_id: uuid::Uuid::new_v4().to_string(),
                store_id: uuid::Uuid::new_v4().to_string(),
                product_name: "Ankara fabric".to_string(),
                description: None,
                price: "2500.00".to_string(),
                expires_in_hours: Some(24),
            },
            UserId::generate(),
        )
        .unwrap();
        assert_eq!(cmd.product_name, "Ankara fabric");
        assert_eq!(cmd.price.amount(), rust_decimal::Decimal::new(250000, 2));
    }

    #[test]
    fn send_instant_product_offer_command_rejects_a_malformed_price() {
        assert!(to_send_instant_product_offer_command(
            SendInstantProductOfferRequest {
                conversation_id: uuid::Uuid::new_v4().to_string(),
                store_id: uuid::Uuid::new_v4().to_string(),
                product_name: "Ankara fabric".to_string(),
                description: None,
                price: "not-a-price".to_string(),
                expires_in_hours: None,
            },
            UserId::generate(),
        )
        .is_err());
    }

    #[test]
    fn send_instant_product_offer_command_rejects_a_malformed_conversation_id() {
        assert!(to_send_instant_product_offer_command(
            SendInstantProductOfferRequest {
                conversation_id: "not-a-uuid".to_string(),
                store_id: uuid::Uuid::new_v4().to_string(),
                product_name: "Ankara fabric".to_string(),
                description: None,
                price: "2500.00".to_string(),
                expires_in_hours: None,
            },
            UserId::generate(),
        )
        .is_err());
    }

    #[test]
    fn respond_to_instant_product_offer_command_maps_action_to_accept_bool() {
        let offer_id = InstantProductOfferId::generate();
        let responder_id = UserId::generate();

        let accept_cmd = to_respond_to_instant_product_offer_command(
            RespondToInstantProductOfferRequest {
                action: "accept".to_string(),
                note: Some("great".to_string()),
            },
            offer_id,
            responder_id,
        );
        assert!(accept_cmd.accept);

        let decline_cmd = to_respond_to_instant_product_offer_command(
            RespondToInstantProductOfferRequest {
                action: "decline".to_string(),
                note: None,
            },
            offer_id,
            responder_id,
        );
        assert!(!decline_cmd.accept);
    }

    #[test]
    fn mark_instant_product_offer_converted_command_parses_valid_fields() {
        let offer_id = InstantProductOfferId::generate();
        let actor_id = UserId::generate();
        let cmd = to_mark_instant_product_offer_converted_command(
            MarkInstantProductOfferConvertedRequest {
                order_id: uuid::Uuid::new_v4().to_string(),
                conversion_value: "2500.00".to_string(),
            },
            offer_id,
            actor_id,
        )
        .unwrap();
        assert_eq!(cmd.offer_id, offer_id);
        assert_eq!(
            cmd.conversion_value.amount(),
            rust_decimal::Decimal::new(250000, 2)
        );
    }

    #[test]
    fn mark_instant_product_offer_converted_command_rejects_a_malformed_order_id() {
        assert!(to_mark_instant_product_offer_converted_command(
            MarkInstantProductOfferConvertedRequest {
                order_id: "not-a-uuid".to_string(),
                conversion_value: "2500.00".to_string(),
            },
            InstantProductOfferId::generate(),
            UserId::generate(),
        )
        .is_err());
    }

    #[test]
    fn send_instant_service_offer_command_parses_valid_fields() {
        let cmd = to_send_instant_service_offer_command(
            SendInstantServiceOfferRequest {
                conversation_id: uuid::Uuid::new_v4().to_string(),
                store_id: uuid::Uuid::new_v4().to_string(),
                service_name: "Hair styling".to_string(),
                description: None,
                price: "3500.00".to_string(),
                expires_in_hours: None,
            },
            UserId::generate(),
        )
        .unwrap();
        assert_eq!(cmd.service_name, "Hair styling");
    }

    #[test]
    fn respond_to_instant_service_offer_command_maps_action_to_accept_bool() {
        let cmd = to_respond_to_instant_service_offer_command(
            RespondToInstantServiceOfferRequest {
                action: "decline".to_string(),
                note: None,
            },
            kudicall_common::InstantServiceOfferId::generate(),
            UserId::generate(),
        );
        assert!(!cmd.accept);
    }

    #[test]
    fn instant_product_offer_response_renders_money_as_decimal_strings() {
        let now = chrono::Utc::now();
        let offer = InstantProductOffer::new(
            InstantProductOfferId::generate(),
            ConversationId::generate(),
            StoreId::generate(),
            UserId::generate(),
            "Ankara fabric".to_string(),
            None,
            Price::new(Money::new(rust_decimal::Decimal::new(250000, 2), Currency::Ngn).unwrap())
                .unwrap(),
            now + chrono::Duration::hours(24),
            now,
        )
        .unwrap();
        let response: InstantProductOfferResponse = offer.into();
        assert_eq!(response.price, "2500.00");
        assert_eq!(response.status, "pending");
        assert!(response.order_id.is_none());
    }
}

#[cfg(test)]
mod conversation_summary_tests {
    use super::*;
    use chrono::{TimeZone, Utc};
    use kudicall_common::{ConversationId, MessageId, StoreId, UserId};
    use kudicall_domain::messaging::{
        ConversationLastMessage, ConversationName, ConversationPerson, ConversationStoreContext,
    };

    fn t0() -> chrono::DateTime<Utc> {
        Utc.timestamp_opt(1_700_000_000, 0).unwrap()
    }

    fn summary(kind: ConversationKind, store: bool) -> ConversationSummary {
        let owner = UserId::generate();
        ConversationSummary {
            conversation: Conversation {
                id: ConversationId::generate(),
                kind,
                name: (kind == ConversationKind::Group)
                    .then(|| ConversationName::from_stored("Trip".to_string())),
                creator_id: owner,
                store_id: None,
                created_at: t0(),
                updated_at: t0(),
            },
            participant_count: 2,
            participants: Vec::new(),
            other_participant: Some(ConversationPerson {
                id: UserId::generate(),
                first_name: Some("Ada".to_string()),
                last_name: Some(" Okafor ".to_string()),
                profile_image_id: Some("img".to_string()),
            }),
            last_message: None,
            unread_count: 4,
            store: store.then(|| ConversationStoreContext {
                id: StoreId::generate(),
                name: "Ada Fabrics".to_string(),
                owner_user_id: owner,
            }),
            assigned_to: None,
        }
    }

    fn test_images() -> ImageUrls {
        ImageUrls::new("https://imagedelivery.net/acct")
    }

    #[test]
    fn the_conversation_type_says_group_store_or_personal() {
        let ty = |s: ConversationSummary| {
            ConversationSummaryResponse::from_summary(s, &test_images()).conversation_type
        };
        assert_eq!(ty(summary(ConversationKind::Group, false)), "group");
        assert_eq!(ty(summary(ConversationKind::Direct, true)), "store");
        assert_eq!(ty(summary(ConversationKind::Direct, false)), "personal");
    }

    #[test]
    fn the_row_shows_the_joined_name_the_unread_count_and_an_empty_last_message() {
        let json = serde_json::to_value(ConversationSummaryResponse::from_summary(
            summary(ConversationKind::Direct, true),
            &test_images(),
        ))
        .unwrap();
        assert_eq!(json["other_participant"]["name"], "Ada Okafor");
        assert_eq!(json["other_participant"]["profile_image_id"], "img");
        assert_eq!(
            json["other_participant"]["profile_image_url"],
            "https://imagedelivery.net/acct/img/public"
        );
        assert_eq!(json["unread_count"], 4);
        assert!(json["last_message"].is_null());
        assert_eq!(json["store"]["name"], "Ada Fabrics");
        assert!(json["store"]["image_url"].is_null());
        assert_eq!(json["last_activity_at"], json["created_at"]);
    }

    #[test]
    fn a_group_row_lists_its_members_with_name_and_image_url() {
        let mut s = summary(ConversationKind::Group, false);
        s.other_participant = None;
        s.participants = vec![
            ConversationPerson {
                id: UserId::generate(),
                first_name: Some("Ada".to_string()),
                last_name: Some("Okafor".to_string()),
                profile_image_id: Some("img-a".to_string()),
            },
            ConversationPerson {
                id: UserId::generate(),
                first_name: None,
                last_name: None,
                profile_image_id: None,
            },
        ];
        let json =
            serde_json::to_value(ConversationSummaryResponse::from_summary(s, &test_images()))
                .unwrap();
        let members = json["participants"].as_array().unwrap();
        assert_eq!(members.len(), 2);
        assert_eq!(members[0]["name"], "Ada Okafor");
        assert_eq!(
            members[0]["profile_image_url"],
            "https://imagedelivery.net/acct/img-a/public"
        );
        assert!(members[1]["name"].is_null());
        assert!(members[1]["profile_image_url"].is_null());
        assert!(json["other_participant"].is_null());
    }

    #[test]
    fn last_message_reports_its_own_receipt_status() {
        use kudicall_domain::messaging::ReceiptStatus;
        for (status, text) in [
            (ReceiptStatus::Sent, "sent"),
            (ReceiptStatus::Delivered, "delivered"),
            (ReceiptStatus::Read, "read"),
        ] {
            let mut s = summary(ConversationKind::Direct, false);
            s.last_message = Some(ConversationLastMessage {
                id: MessageId::generate(),
                sender_id: UserId::generate(),
                kind: MessageKind::Text,
                body: "hi".to_string(),
                created_at: t0(),
                status,
            });
            let json =
                serde_json::to_value(ConversationSummaryResponse::from_summary(s, &test_images()))
                    .unwrap();
            assert_eq!(json["last_message"]["status"], text);
        }
    }

    #[test]
    fn a_long_preview_is_cut_on_a_character_boundary_with_an_ellipsis() {
        let last = |body: String| {
            let mut s = summary(ConversationKind::Direct, false);
            s.last_message = Some(ConversationLastMessage {
                id: MessageId::generate(),
                sender_id: UserId::generate(),
                kind: MessageKind::Text,
                body,
                created_at: t0() + chrono::Duration::seconds(5),
                status: kudicall_domain::messaging::ReceiptStatus::Sent,
            });
            serde_json::to_value(ConversationSummaryResponse::from_summary(s, &test_images()))
                .unwrap()
        };
        let short = last("hello".to_string());
        assert_eq!(short["last_message"]["preview"], "hello");
        assert_eq!(short["last_message"]["kind"], "text");
        assert_ne!(
            short["last_activity_at"], short["created_at"],
            "the last message sets activity"
        );

        // 200 two-byte characters: cutting by bytes would split one.
        let long = last("\u{e9}".repeat(200));
        let preview = long["last_message"]["preview"].as_str().unwrap();
        assert_eq!(preview.chars().count(), 121);
        assert!(preview.ends_with('\u{2026}'));
        let exact = last("a".repeat(120));
        assert_eq!(
            exact["last_message"]["preview"].as_str().unwrap().len(),
            120
        );
    }
}

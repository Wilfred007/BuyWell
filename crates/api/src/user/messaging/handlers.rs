//! Messaging handlers: `/v1/messaging/conversations*`.

use std::sync::Arc;

use actix_web::web;
use uuid::Uuid;

use kudicall_app::messaging::accept_chat_request::AcceptChatRequest;
use kudicall_app::messaging::add_chat_request_message::AddChatRequestMessage;
use kudicall_app::messaging::add_participant::AddParticipant;
use kudicall_app::messaging::advance_read_state::AdvanceReadState;
use kudicall_app::messaging::assign_conversation::AssignConversation;
use kudicall_app::messaging::change_reaction::ChangeReaction;
use kudicall_app::messaging::convert_instant_product_offer::ConvertInstantProductOffer;
use kudicall_app::messaging::create_direct_conversation::CreateDirectConversation;
use kudicall_app::messaging::create_group_conversation::CreateGroupConversation;
use kudicall_app::messaging::decline_chat_request::DeclineChatRequest;
use kudicall_app::messaging::delete_message::DeleteMessage;
use kudicall_app::messaging::edit_message::EditMessage;
use kudicall_app::messaging::forward_message::ForwardMessage;
use kudicall_app::messaging::get_active_location_sessions::GetActiveLocationSessions;
use kudicall_app::messaging::get_chat_request_messages::GetChatRequestMessages;
use kudicall_app::messaging::get_conversation::GetConversation;
use kudicall_app::messaging::get_conversation_livekit_token::GetConversationLivekitToken;
use kudicall_app::messaging::get_instant_product_offer::GetInstantProductOffer;
use kudicall_app::messaging::get_instant_service_offer::GetInstantServiceOffer;
use kudicall_app::messaging::get_location_history::GetLocationHistory;
use kudicall_app::messaging::get_my_assigned_chats::GetMyAssignedChats;
use kudicall_app::messaging::get_team_workload::GetTeamWorkload;
use kudicall_app::messaging::get_unassigned_chats::GetUnassignedChats;
use kudicall_app::messaging::list_broadcast_recipients::ListBroadcastRecipients;
use kudicall_app::messaging::list_group_conversations::ListGroupConversations;
use kudicall_app::messaging::list_incoming_chat_requests::ListIncomingChatRequests;
use kudicall_app::messaging::list_messages::ListMessages;
use kudicall_app::messaging::list_my_chat_requests::ListMyChatRequests;
use kudicall_app::messaging::list_reactions::ListReactions;
use kudicall_app::messaging::list_store_chat_requests::ListStoreChatRequests;
use kudicall_app::messaging::list_user_conversations::ListUserConversations;
use kudicall_app::messaging::mark_instant_product_offer_converted::MarkInstantProductOfferConverted;
use kudicall_app::messaging::pause_location_sharing::{
    PauseLocationSharing, PauseLocationSharingCommand,
};
use kudicall_app::messaging::publish_typing::PublishTyping;
use kudicall_app::messaging::reply_to_message::ReplyToMessage;
use kudicall_app::messaging::request_money::RequestMoney;
use kudicall_app::messaging::resolve_conversation::ResolveConversation;
use kudicall_app::messaging::respond_to_instant_product_offer::RespondToInstantProductOffer;
use kudicall_app::messaging::respond_to_instant_service_offer::RespondToInstantServiceOffer;
use kudicall_app::messaging::resume_location_sharing::{
    ResumeLocationSharing, ResumeLocationSharingCommand,
};
use kudicall_app::messaging::send_attachment::SendAttachment;
use kudicall_app::messaging::send_broadcast::SendBroadcast;
use kudicall_app::messaging::send_instant_product_offer::SendInstantProductOffer;
use kudicall_app::messaging::send_instant_service_offer::SendInstantServiceOffer;
use kudicall_app::messaging::send_location_update::SendLocationUpdate;
use kudicall_app::messaging::send_message::SendMessage;
use kudicall_app::messaging::start_chat_request::StartChatRequest;
use kudicall_app::messaging::start_location_sharing::StartLocationSharing;
use kudicall_app::messaging::stop_location_sharing::{
    StopLocationSharing, StopLocationSharingCommand,
};
use kudicall_app::messaging::transfer_conversation::TransferConversation;
use kudicall_app::messaging::transfer_money::TransferMoney;
use kudicall_app::messaging::unassign_conversation::UnassignConversation;
use kudicall_app::messaging::update_chat_availability::UpdateChatAvailability;
use kudicall_app::wallet::transfer_funds::TransferOutcome;
use kudicall_common::{
    ChatRequestId, ConversationId, InstantProductOfferId, InstantServiceOfferId,
    LocationSharingSessionId, MessageId, StoreId,
};

use crate::authz::{Authorized, UseMessaging};
use crate::error::ApiError;
use crate::extractor::{Idempotent, ValidatedJson};
use crate::image_url::ImageUrls;
use crate::openapi::tags;
use crate::user::messaging::dto::{
    summarize_reactions, to_accept_chat_request_command, to_add_participant_command,
    to_assign_conversation_command, to_chat_transfer_command, to_create_conversation_command,
    to_decline_chat_request_store_id, to_delete_message_command, to_edit_message_command,
    to_forward_message_command, to_list_broadcast_recipients_command, to_list_messages_command,
    to_mark_instant_product_offer_converted_command, to_mark_read_command, to_reaction_command,
    to_reply_message_command, to_request_money_command, to_resolve_conversation_command,
    to_respond_to_instant_product_offer_command, to_respond_to_instant_service_offer_command,
    to_send_attachment_command, to_send_broadcast_command, to_send_image_command,
    to_send_instant_product_offer_command, to_send_instant_service_offer_command,
    to_send_location_update_command, to_send_message_command, to_start_chat_request_command,
    to_start_location_sharing_command, to_transfer_conversation_command, to_typing_command,
    to_unassign_conversation_command, AcceptChatRequestRequest, AcceptChatRequestResponse,
    AddChatRequestMessageRequest, AddParticipantRequest, AssignConversationRequest,
    BroadcastReceiptResponse, BroadcastRecipientResponse, BroadcastRecipientsQuery,
    BroadcastRecipientsResponse, ChatAssignmentResponse, ChatRequestMessageResponse,
    ChatTransferAccepted, ChatTransferRequest, ConversationCreated, ConversationIdListResponse,
    ConversationResponse, ConversationRoomAccessResponse, ConversationSummaryListResponse,
    ConversationSummaryResponse, ConversationWithParticipantsResponse, ConvertedProductResponse,
    CreateConversationCommand, CreateConversationRequest, DeclineChatRequestRequest, DoneResponse,
    EditMessageRequest, ForwardMessageRequest, InstantProductOfferResponse,
    InstantServiceOfferResponse, ListChatRequestMessagesResponse, ListChatRequestsResponse,
    ListConversationsResponse, ListMessagesQuery, ListMessagesResponse, LocationHistoryResponse,
    LocationSessionListResponse, LocationSharingSessionResponse, LocationUpdateResponse,
    MarkInstantProductOfferConvertedRequest, MarkReadRequest, MessageResponse, MessageSent,
    MessagesForwarded, ReactionListResponse, ReactionRequest, ReadStateResponse,
    ReplyMessageRequest, RequestMoneyCreated, RequestMoneyRequest, RequestMoneyResponse,
    RespondToInstantProductOfferRequest, RespondToInstantServiceOfferRequest,
    SendAttachmentRequest, SendBroadcastRequest, SendImageRequest, SendInstantProductOfferRequest,
    SendInstantServiceOfferRequest, SendLocationUpdateRequest, SendMessageRequest,
    StartChatRequestRequest, StartChatRequestResponse, StartLocationSharingRequest, StoreIdQuery,
    TeamWorkloadResponse, TransferConversationRequest, TypingRequest,
    UpdateChatAvailabilityRequest,
};

/// Start a direct (1:1) or group conversation.
///
/// A direct conversation is de-duplicated: calling this again for the same
/// pair returns the existing conversation rather than creating a second one.
/// To chat with a store, give `store_id` instead of `other_user_id`: the server
/// picks the store's owner as the other participant and tags the conversation
/// with the store, so the client never has to know who the owner is. Asking
/// again for the same store returns the same conversation. Requires
/// `use_messaging`, held by every role.
#[utoipa::path(
    post,
    path = "/v1/messaging/conversations",
    tag = tags::CHAT,
    request_body = CreateConversationRequest,
    responses(
        (status = 201, description = "The conversation (new, or the existing direct one)", body = ConversationResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "A named participant does not resolve to a real user, or the store does not exist or is suspended", body = ApiError),
        (status = 422, description = "Invalid field value or combination, or a store owner asking for a chat with their own store", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn create_conversation_handler(
    actor: Authorized<UseMessaging>,
    body: ValidatedJson<CreateConversationRequest>,
    direct_uc: web::Data<Arc<CreateDirectConversation>>,
    group_uc: web::Data<Arc<CreateGroupConversation>>,
) -> Result<ConversationCreated, ApiError> {
    let cmd = to_create_conversation_command(body.into_inner(), actor.user_id())?;
    let conversation = match cmd {
        CreateConversationCommand::Direct(cmd) => direct_uc.execute(cmd).await?,
        CreateConversationCommand::Group(cmd) => group_uc.execute(cmd).await?,
    };
    Ok(ConversationCreated(conversation.into()))
}

/// List the caller's conversations.
///
/// One call gives a whole chat list: newest activity first, each row with the
/// other participant, the last message, the unread count and the store context,
/// so the app needs no request per row. Requires `use_messaging`, held by every
/// role. Not paginated.
#[utoipa::path(
    get,
    path = "/v1/messaging/conversations",
    tag = tags::CHAT,
    responses(
        (status = 200, description = "The caller's conversations, newest activity first", body = ConversationSummaryListResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_conversations_handler(
    actor: Authorized<UseMessaging>,
    uc: web::Data<Arc<ListUserConversations>>,
    images: web::Data<ImageUrls>,
) -> Result<web::Json<ConversationSummaryListResponse>, ApiError> {
    let conversations = uc.execute(actor.user_id()).await?;
    Ok(web::Json(ConversationSummaryListResponse {
        conversations: conversations
            .into_iter()
            .map(|c| ConversationSummaryResponse::from_summary(c, &images))
            .collect(),
    }))
}

#[utoipa::path(get, path = "/v1/messaging/groups", tag = tags::CHAT,
    responses((status = 200, body = ListConversationsResponse),
        (status = 401, body = ApiError)), security(("bearer_auth" = [])))]
pub async fn list_groups_handler(
    actor: Authorized<UseMessaging>,
    uc: web::Data<Arc<ListGroupConversations>>,
) -> Result<web::Json<ListConversationsResponse>, ApiError> {
    let groups = uc.execute(actor.user_id()).await?;
    Ok(web::Json(ListConversationsResponse {
        conversations: groups.into_iter().map(Into::into).collect(),
    }))
}

#[utoipa::path(get, path = "/v1/messaging/conversations/{id}/livekit-token", tag = tags::CHAT,
    params(("id" = String, Path)), responses(
        (status = 200, body = ConversationRoomAccessResponse),
        (status = 401, body = ApiError), (status = 404, body = ApiError)),
    security(("bearer_auth" = [])))]
pub async fn get_conversation_livekit_token_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    uc: web::Data<Arc<GetConversationLivekitToken>>,
) -> Result<web::Json<ConversationRoomAccessResponse>, ApiError> {
    let access = uc
        .execute(
            ConversationId::from_uuid(path.into_inner()),
            actor.user_id(),
        )
        .await?;
    Ok(web::Json(access.into()))
}

#[utoipa::path(get, path = "/v1/messaging/stores/{store_id}/broadcast-recipients", tag = tags::CHAT,
    params(("store_id" = String, Path), BroadcastRecipientsQuery), responses(
        (status = 200, body = BroadcastRecipientsResponse),
        (status = 401, body = ApiError), (status = 404, body = ApiError),
        (status = 422, body = ApiError)), security(("bearer_auth" = [])))]
pub async fn list_broadcast_recipients_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    query: web::Query<BroadcastRecipientsQuery>,
    uc: web::Data<Arc<ListBroadcastRecipients>>,
) -> Result<web::Json<BroadcastRecipientsResponse>, ApiError> {
    let command = to_list_broadcast_recipients_command(
        query.into_inner(),
        StoreId::from_uuid(path.into_inner()),
        actor.user_id(),
    )?;
    let limit = command.limit as usize;
    let recipients = uc.execute(command).await?;
    let next_before = if recipients.len() == limit {
        recipients
            .last()
            .map(|recipient| recipient.user_id.to_string())
    } else {
        None
    };
    Ok(web::Json(BroadcastRecipientsResponse {
        recipients: recipients
            .into_iter()
            .map(BroadcastRecipientResponse::from)
            .collect(),
        next_before,
    }))
}

#[utoipa::path(post, path = "/v1/messaging/stores/{store_id}/broadcasts", tag = tags::CHAT,
    params(("store_id" = String, Path),
        ("Idempotency-Key" = String, Header, description = "Client-generated UUID. Required.")),
    request_body = SendBroadcastRequest, responses(
        (status = 200, body = BroadcastReceiptResponse),
        (status = 400, body = ApiError), (status = 401, body = ApiError),
        (status = 404, body = ApiError), (status = 409, body = ApiError),
        (status = 422, body = ApiError)), security(("bearer_auth" = [])))]
pub async fn send_broadcast_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    idempotent: Idempotent,
    body: ValidatedJson<SendBroadcastRequest>,
    uc: web::Data<Arc<SendBroadcast>>,
) -> Result<web::Json<BroadcastReceiptResponse>, ApiError> {
    let command = to_send_broadcast_command(
        body.into_inner(),
        StoreId::from_uuid(path.into_inner()),
        actor.user_id(),
        idempotent.key,
    )?;
    Ok(web::Json(uc.execute(command).await?.into()))
}

/// Get one conversation and its participants.
///
/// Requires `use_messaging`, and the caller must already be a participant —
/// a non-participant and a nonexistent id both return 404, never 403.
#[utoipa::path(
    get,
    path = "/v1/messaging/conversations/{id}",
    tag = tags::CHAT,
    params(("id" = String, Path, description = "The conversation's id")),
    responses(
        (status = 200, description = "The conversation and its participants", body = ConversationWithParticipantsResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such conversation, or the caller is not a participant", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_conversation_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    uc: web::Data<Arc<GetConversation>>,
) -> Result<web::Json<ConversationWithParticipantsResponse>, ApiError> {
    let id = ConversationId::from_uuid(path.into_inner());
    let result = uc.execute(id, actor.user_id()).await?;
    Ok(web::Json(result.into()))
}

/// Add a registered user to an existing group conversation.
///
/// Any current participant may add another — there is no role gate.
/// Requires `use_messaging`. Rejects a direct conversation's id (its
/// participants are fixed at creation).
#[utoipa::path(
    post,
    path = "/v1/messaging/conversations/{id}/participants",
    tag = tags::CHAT,
    params(("id" = String, Path, description = "The conversation's id")),
    request_body = AddParticipantRequest,
    responses(
        (status = 200, description = "The user was added", body = ConversationResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such conversation, the caller is not a participant, or the target user does not exist", body = ApiError),
        (status = 422, description = "The conversation is direct, or already at capacity", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn add_participant_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    body: ValidatedJson<AddParticipantRequest>,
    add_uc: web::Data<Arc<AddParticipant>>,
    get_uc: web::Data<Arc<GetConversation>>,
) -> Result<web::Json<ConversationResponse>, ApiError> {
    let id = ConversationId::from_uuid(path.into_inner());
    let cmd = to_add_participant_command(body.into_inner(), id, actor.user_id())?;
    add_uc.execute(cmd).await?;
    let result = get_uc.execute(id, actor.user_id()).await?;
    Ok(web::Json(result.conversation.into()))
}

/// Send a plain-text message into a conversation.
///
/// Requires `use_messaging`, and the caller must already be a participant.
#[utoipa::path(
    post,
    path = "/v1/messaging/conversations/{id}/messages",
    tag = tags::CHAT,
    params(("id" = String, Path, description = "The conversation's id")),
    request_body = SendMessageRequest,
    responses(
        (status = 201, description = "The sent message", body = MessageResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such conversation, or the caller is not a participant", body = ApiError),
        (status = 422, description = "Empty or over-length message body", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn send_message_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    body: ValidatedJson<SendMessageRequest>,
    uc: web::Data<Arc<SendMessage>>,
) -> Result<MessageSent, ApiError> {
    let id = ConversationId::from_uuid(path.into_inner());
    let cmd = to_send_message_command(body.into_inner(), id, actor.user_id());
    let message = uc.execute(cmd).await?;
    Ok(MessageSent(MessageResponse::try_from(message)?))
}

/// Create a pending payment request for another participant. No ledger entry
/// or balance movement occurs until a separate transfer is accepted.
#[utoipa::path(
    post,
    path = "/v1/messaging/conversations/{id}/money-requests",
    tag = tags::CHAT,
    params(
        ("id" = String, Path, description = "The conversation's id"),
        ("Idempotency-Key" = String, Header, description = "Client-generated UUID. Required."),
    ),
    request_body = RequestMoneyRequest,
    responses(
        (status = 201, description = "The created request, or an exact replay", body = RequestMoneyResponse),
        (status = 400, description = "Malformed JSON or idempotency key", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "Conversation or payer is not visible to the caller", body = ApiError),
        (status = 409, description = "Idempotency key reused with a different request", body = ApiError),
        (status = 422, description = "Invalid amount, currency, note, or self-request", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn request_money_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    idempotent: Idempotent,
    body: ValidatedJson<RequestMoneyRequest>,
    uc: web::Data<Arc<RequestMoney>>,
) -> Result<RequestMoneyCreated, ApiError> {
    let command = to_request_money_command(
        body.into_inner(),
        ConversationId::from_uuid(path.into_inner()),
        actor.user_id(),
        idempotent.key,
    )?;
    Ok(RequestMoneyCreated(uc.execute(command).await?.into()))
}

/// Move funds to another participant and queue a ledger-backed timeline message.
#[utoipa::path(
    post,
    path = "/v1/messaging/conversations/{id}/transfers",
    tag = tags::CHAT,
    params(
        ("id" = String, Path, description = "The conversation's id"),
        ("Idempotency-Key" = String, Header, description = "Client-generated UUID. Required."),
    ),
    request_body = ChatTransferRequest,
    responses(
        (status = 202, description = "Ledger transfer committed; timeline delivery queued", body = ChatTransferAccepted),
        (status = 400, description = "Malformed JSON or idempotency key", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "Conversation, participant, or sender wallet not found", body = ApiError),
        (status = 409, description = "Idempotency key reused with a different request", body = ApiError),
        (status = 422, description = "Invalid amount, currency, note, self-transfer, or insufficient funds", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn transfer_money_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    idempotent: Idempotent,
    body: ValidatedJson<ChatTransferRequest>,
    uc: web::Data<Arc<TransferMoney>>,
) -> Result<ChatTransferAccepted, ApiError> {
    let command = to_chat_transfer_command(
        body.into_inner(),
        ConversationId::from_uuid(path.into_inner()),
        actor.user_id(),
        idempotent.key,
    )?;
    let receipt = match uc.execute(command).await? {
        TransferOutcome::Executed(receipt) | TransferOutcome::Replayed(receipt) => receipt,
    };
    Ok(receipt.into())
}

/// Send a confirmed audio attachment.
#[utoipa::path(post, path = "/v1/messaging/conversations/{id}/messages/audio", tag = tags::CHAT,
    params(("id" = String, Path)), request_body = SendAttachmentRequest,
    responses((status = 201, body = MessageResponse), (status = 401, body = ApiError),
        (status = 404, body = ApiError), (status = 409, body = ApiError),
        (status = 422, body = ApiError)),
    security(("bearer_auth" = [])))]
pub async fn send_audio_message_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    body: ValidatedJson<SendAttachmentRequest>,
    uc: web::Data<Arc<SendAttachment>>,
) -> Result<MessageSent, ApiError> {
    let command = to_send_attachment_command(
        body.into_inner(),
        ConversationId::from_uuid(path.into_inner()),
        actor.user_id(),
        kudicall_domain::messaging::MessageKind::Audio,
    )?;
    Ok(MessageSent(MessageResponse::try_from(
        uc.execute(command).await?,
    )?))
}

/// Send a confirmed file attachment.
#[utoipa::path(post, path = "/v1/messaging/conversations/{id}/messages/file", tag = tags::CHAT,
    params(("id" = String, Path)), request_body = SendAttachmentRequest,
    responses((status = 201, body = MessageResponse), (status = 401, body = ApiError),
        (status = 404, body = ApiError), (status = 409, body = ApiError),
        (status = 422, body = ApiError)),
    security(("bearer_auth" = [])))]
pub async fn send_file_message_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    body: ValidatedJson<SendAttachmentRequest>,
    uc: web::Data<Arc<SendAttachment>>,
) -> Result<MessageSent, ApiError> {
    let command = to_send_attachment_command(
        body.into_inner(),
        ConversationId::from_uuid(path.into_inner()),
        actor.user_id(),
        kudicall_domain::messaging::MessageKind::File,
    )?;
    Ok(MessageSent(MessageResponse::try_from(
        uc.execute(command).await?,
    )?))
}

/// Send a confirmed image with an optional caption and size.
#[utoipa::path(post, path = "/v1/messaging/conversations/{id}/messages/image", tag = tags::CHAT,
    params(("id" = String, Path)), request_body = SendImageRequest,
    responses((status = 201, body = MessageResponse), (status = 401, body = ApiError),
        (status = 404, body = ApiError), (status = 409, body = ApiError),
        (status = 422, body = ApiError)),
    security(("bearer_auth" = [])))]
pub async fn send_image_message_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    body: ValidatedJson<SendImageRequest>,
    uc: web::Data<Arc<SendAttachment>>,
) -> Result<MessageSent, ApiError> {
    let command = to_send_image_command(
        body.into_inner(),
        ConversationId::from_uuid(path.into_inner()),
        actor.user_id(),
    )?;
    Ok(MessageSent(MessageResponse::try_from(
        uc.execute(command).await?,
    )?))
}

/// Reply to a visible message in the route conversation.
#[utoipa::path(post, path = "/v1/messaging/conversations/{id}/messages/{message_id}/reply", tag = tags::CHAT,
    params(("id" = String, Path), ("message_id" = String, Path)), request_body = ReplyMessageRequest,
    responses((status = 201, body = MessageResponse), (status = 401, body = ApiError),
        (status = 404, body = ApiError), (status = 422, body = ApiError)),
    security(("bearer_auth" = [])))]
pub async fn reply_message_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<(Uuid, Uuid)>,
    body: ValidatedJson<ReplyMessageRequest>,
    uc: web::Data<Arc<ReplyToMessage>>,
) -> Result<MessageSent, ApiError> {
    let (conversation_id, message_id) = path.into_inner();
    let command = to_reply_message_command(
        body.into_inner(),
        ConversationId::from_uuid(conversation_id),
        MessageId::from_uuid(message_id),
        actor.user_id(),
    );
    Ok(MessageSent(MessageResponse::try_from(
        uc.execute(command).await?,
    )?))
}

/// Forward a visible message to existing accessible conversations.
#[utoipa::path(post, path = "/v1/messaging/messages/{message_id}/forward", tag = tags::CHAT,
    params(("message_id" = String, Path)), request_body = ForwardMessageRequest,
    responses((status = 201, body = ListMessagesResponse), (status = 401, body = ApiError),
        (status = 404, body = ApiError), (status = 422, body = ApiError)),
    security(("bearer_auth" = [])))]
pub async fn forward_message_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    body: ValidatedJson<ForwardMessageRequest>,
    uc: web::Data<Arc<ForwardMessage>>,
) -> Result<MessagesForwarded, ApiError> {
    let command = to_forward_message_command(
        body.into_inner(),
        MessageId::from_uuid(path.into_inner()),
        actor.user_id(),
    )?;
    let messages = uc
        .execute(command)
        .await?
        .into_iter()
        .map(MessageResponse::try_from)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(MessagesForwarded(ListMessagesResponse { messages }))
}

/// List a conversation's messages, newest-first.
///
/// Requires `use_messaging`, and the caller must already be a participant.
/// **v1 limitation:** there is no realtime push yet (that's Phase 13 /
/// P12-04) — a client must poll this endpoint for new messages.
#[utoipa::path(
    get,
    path = "/v1/messaging/conversations/{id}/messages",
    tag = tags::CHAT,
    params(
        ("id" = String, Path, description = "The conversation's id"),
        ("limit" = Option<u32>, Query, description = "Page size, default 50, clamped to 100"),
        ("before" = Option<String>, Query, description = "The last message id of the previous page"),
    ),
    responses(
        (status = 200, description = "A page of messages, newest-first", body = ListMessagesResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such conversation, or the caller is not a participant", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_messages_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    query: web::Query<ListMessagesQuery>,
    uc: web::Data<Arc<ListMessages>>,
) -> Result<web::Json<ListMessagesResponse>, ApiError> {
    let id = ConversationId::from_uuid(path.into_inner());
    let cmd = to_list_messages_command(query.into_inner(), id, actor.user_id())?;
    let messages = uc.execute(cmd).await?;
    let messages = messages
        .into_iter()
        .map(MessageResponse::try_from)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(web::Json(ListMessagesResponse { messages }))
}

#[utoipa::path(put, path = "/v1/messaging/conversations/{id}/read", tag = tags::CHAT,
    params(("id" = String, Path)), request_body = MarkReadRequest,
    responses((status = 200, body = ReadStateResponse), (status = 404, body = ApiError),
        (status = 422, body = ApiError)), security(("bearer_auth" = [])))]
pub async fn mark_read_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    body: ValidatedJson<MarkReadRequest>,
    uc: web::Data<Arc<AdvanceReadState>>,
) -> Result<web::Json<ReadStateResponse>, ApiError> {
    let command = to_mark_read_command(
        body.into_inner(),
        ConversationId::from_uuid(path.into_inner()),
        actor.user_id(),
    )?;
    Ok(web::Json(uc.execute(command).await?.into()))
}

#[utoipa::path(post, path = "/v1/messaging/conversations/{id}/typing", tag = tags::CHAT,
    params(("id" = String, Path)), request_body = TypingRequest,
    responses((status = 200, body = DoneResponse), (status = 404, body = ApiError)),
    security(("bearer_auth" = [])))]
pub async fn publish_typing_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    body: ValidatedJson<TypingRequest>,
    uc: web::Data<Arc<PublishTyping>>,
) -> Result<web::Json<DoneResponse>, ApiError> {
    uc.execute(to_typing_command(
        body.into_inner(),
        ConversationId::from_uuid(path.into_inner()),
        actor.user_id(),
    ))
    .await?;
    Ok(web::Json(DoneResponse { done: true }))
}

#[utoipa::path(post, path = "/v1/messaging/messages/{message_id}/reactions", tag = tags::CHAT,
    params(("message_id" = String, Path)), request_body = ReactionRequest,
    responses((status = 200, body = DoneResponse), (status = 404, body = ApiError),
        (status = 422, body = ApiError)), security(("bearer_auth" = [])))]
pub async fn add_reaction_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    body: ValidatedJson<ReactionRequest>,
    uc: web::Data<Arc<ChangeReaction>>,
) -> Result<web::Json<DoneResponse>, ApiError> {
    uc.execute(to_reaction_command(
        body.into_inner(),
        MessageId::from_uuid(path.into_inner()),
        actor.user_id(),
        true,
    )?)
    .await?;
    Ok(web::Json(DoneResponse { done: true }))
}

#[utoipa::path(delete, path = "/v1/messaging/messages/{message_id}/reactions", tag = tags::CHAT,
    params(("message_id" = String, Path)), request_body = ReactionRequest,
    responses((status = 200, body = DoneResponse), (status = 404, body = ApiError),
        (status = 422, body = ApiError)), security(("bearer_auth" = [])))]
pub async fn remove_reaction_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    body: ValidatedJson<ReactionRequest>,
    uc: web::Data<Arc<ChangeReaction>>,
) -> Result<web::Json<DoneResponse>, ApiError> {
    uc.execute(to_reaction_command(
        body.into_inner(),
        MessageId::from_uuid(path.into_inner()),
        actor.user_id(),
        false,
    )?)
    .await?;
    Ok(web::Json(DoneResponse { done: true }))
}

#[utoipa::path(get, path = "/v1/messaging/messages/{message_id}/reactions", tag = tags::CHAT,
    params(("message_id" = String, Path)),
    responses((status = 200, body = ReactionListResponse), (status = 404, body = ApiError)),
    security(("bearer_auth" = [])))]
pub async fn list_reactions_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    uc: web::Data<Arc<ListReactions>>,
) -> Result<web::Json<ReactionListResponse>, ApiError> {
    let reactions = uc
        .execute(actor.user_id(), MessageId::from_uuid(path.into_inner()))
        .await?;
    Ok(web::Json(summarize_reactions(reactions, actor.user_id())))
}

#[utoipa::path(patch, path = "/v1/messaging/messages/{message_id}", tag = tags::CHAT,
    params(("message_id" = String, Path)), request_body = EditMessageRequest,
    responses((status = 200, body = MessageResponse), (status = 404, body = ApiError),
        (status = 409, body = ApiError), (status = 422, body = ApiError)), security(("bearer_auth" = [])))]
pub async fn edit_message_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    body: ValidatedJson<EditMessageRequest>,
    uc: web::Data<Arc<EditMessage>>,
) -> Result<web::Json<MessageResponse>, ApiError> {
    let detail = uc
        .execute(to_edit_message_command(
            body.into_inner(),
            MessageId::from_uuid(path.into_inner()),
            actor.user_id(),
        ))
        .await?;
    Ok(web::Json(MessageResponse::try_from(detail)?))
}

#[utoipa::path(delete, path = "/v1/messaging/messages/{message_id}", tag = tags::CHAT,
    params(("message_id" = String, Path)),
    responses((status = 200, body = DoneResponse), (status = 404, body = ApiError)),
    security(("bearer_auth" = [])))]
pub async fn delete_message_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    uc: web::Data<Arc<DeleteMessage>>,
) -> Result<web::Json<DoneResponse>, ApiError> {
    uc.execute(to_delete_message_command(
        MessageId::from_uuid(path.into_inner()),
        actor.user_id(),
    ))
    .await?;
    Ok(web::Json(DoneResponse { done: true }))
}

// ── Team chat routing ────────────────────────────────────────────────────

/// Manually assign a conversation to a store team member.
///
/// Requires `use_messaging`, and the caller must be an `Owner`/`Manager` on
/// the store's team. Refuses to re-assign a conversation that already has
/// an active assignment — use the transfer endpoint instead.
#[utoipa::path(
    post,
    path = "/v1/messaging/conversations/{id}/assign",
    tag = tags::CHAT,
    params(("id" = String, Path, description = "The conversation's id")),
    request_body = AssignConversationRequest,
    responses(
        (status = 200, description = "The new assignment", body = ChatAssignmentResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller lacks a chat-management role on this store's team", body = ApiError),
        (status = 409, description = "The conversation already has an active assignment", body = ApiError),
        (status = 422, description = "The assignee is not a member of this store's team", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn assign_conversation_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    body: ValidatedJson<AssignConversationRequest>,
    uc: web::Data<Arc<AssignConversation>>,
) -> Result<web::Json<ChatAssignmentResponse>, ApiError> {
    let id = ConversationId::from_uuid(path.into_inner());
    let cmd = to_assign_conversation_command(body.into_inner(), id, actor.user_id())?;
    let assignment = uc.execute(cmd).await?;
    Ok(web::Json(assignment.into()))
}

/// Transfer a conversation's assignment to a different team member.
///
/// Requires `use_messaging`. The caller must be either the conversation's
/// current assignee, or an `Owner`/`Manager` on the store's team.
#[utoipa::path(
    post,
    path = "/v1/messaging/conversations/{id}/transfer",
    tag = tags::CHAT,
    params(("id" = String, Path, description = "The conversation's id")),
    request_body = TransferConversationRequest,
    responses(
        (status = 200, description = "The new assignment", body = ChatAssignmentResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller is neither the current assignee nor a chat manager", body = ApiError),
        (status = 404, description = "The conversation has no active assignment", body = ApiError),
        (status = 422, description = "The new assignee is not a member of this store's team", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn transfer_conversation_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    body: ValidatedJson<TransferConversationRequest>,
    uc: web::Data<Arc<TransferConversation>>,
) -> Result<web::Json<ChatAssignmentResponse>, ApiError> {
    let id = ConversationId::from_uuid(path.into_inner());
    let cmd = to_transfer_conversation_command(body.into_inner(), id, actor.user_id())?;
    let assignment = uc.execute(cmd).await?;
    Ok(web::Json(assignment.into()))
}

/// Return a conversation to its store's unassigned queue.
///
/// Requires `use_messaging`, and the caller must be an `Owner`/`Manager` on
/// the store's team — unlike transfer/resolve, the current assignee alone
/// may not unassign their own chat.
#[utoipa::path(
    post,
    path = "/v1/messaging/conversations/{id}/unassign",
    tag = tags::CHAT,
    params(("id" = String, Path, description = "The conversation's id")),
    responses(
        (status = 200, description = "The conversation was unassigned", body = DoneResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller lacks a chat-management role on this store's team", body = ApiError),
        (status = 404, description = "The conversation has no active assignment", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn unassign_conversation_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    uc: web::Data<Arc<UnassignConversation>>,
) -> Result<web::Json<DoneResponse>, ApiError> {
    let id = ConversationId::from_uuid(path.into_inner());
    let cmd = to_unassign_conversation_command(id, actor.user_id());
    uc.execute(cmd).await?;
    Ok(web::Json(DoneResponse { done: true }))
}

/// Mark a conversation's active assignment as resolved.
///
/// Requires `use_messaging`. The caller must be either the conversation's
/// current assignee, or an `Owner`/`Manager` on the store's team.
#[utoipa::path(
    post,
    path = "/v1/messaging/conversations/{id}/resolve",
    tag = tags::CHAT,
    params(("id" = String, Path, description = "The conversation's id")),
    responses(
        (status = 200, description = "The conversation was resolved", body = DoneResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller is neither the current assignee nor a chat manager", body = ApiError),
        (status = 404, description = "The conversation has no active assignment", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn resolve_conversation_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    uc: web::Data<Arc<ResolveConversation>>,
) -> Result<web::Json<DoneResponse>, ApiError> {
    let id = ConversationId::from_uuid(path.into_inner());
    let cmd = to_resolve_conversation_command(id, actor.user_id());
    uc.execute(cmd).await?;
    Ok(web::Json(DoneResponse { done: true }))
}

/// List a store's unassigned conversations.
///
/// Requires `use_messaging`, and the caller must be a member of the store's
/// team (any role).
#[utoipa::path(
    get,
    path = "/v1/messaging/team/unassigned",
    tag = tags::CHAT,
    params(("store_id" = String, Query, description = "The store to list unassigned chats for")),
    responses(
        (status = 200, description = "The store's unassigned conversations", body = ConversationIdListResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 422, description = "The caller is not a member of this store's team", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_unassigned_chats_handler(
    actor: Authorized<UseMessaging>,
    query: web::Query<StoreIdQuery>,
    uc: web::Data<Arc<GetUnassignedChats>>,
) -> Result<web::Json<ConversationIdListResponse>, ApiError> {
    let store_id = query.store_id()?;
    let ids = uc.execute(store_id, actor.user_id()).await?;
    Ok(web::Json(ids.into()))
}

/// List conversations currently assigned to the caller within one store.
///
/// Requires `use_messaging`. Self-scoped — no separate authorization check.
#[utoipa::path(
    get,
    path = "/v1/messaging/team/my-chats",
    tag = tags::CHAT,
    params(("store_id" = String, Query, description = "The store to list the caller's assigned chats for")),
    responses(
        (status = 200, description = "The caller's currently-assigned conversations", body = ConversationIdListResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_my_assigned_chats_handler(
    actor: Authorized<UseMessaging>,
    query: web::Query<StoreIdQuery>,
    uc: web::Data<Arc<GetMyAssignedChats>>,
) -> Result<web::Json<ConversationIdListResponse>, ApiError> {
    let store_id = query.store_id()?;
    let ids = uc.execute(actor.user_id(), store_id).await?;
    Ok(web::Json(ids.into()))
}

/// Read a store's team chat-workload dashboard.
///
/// Requires `use_messaging`, and the caller must be an `Owner`/`Manager` on
/// the store's team.
#[utoipa::path(
    get,
    path = "/v1/messaging/team/workload",
    tag = tags::CHAT,
    params(("store_id" = String, Query, description = "The store to read the dashboard for")),
    responses(
        (status = 200, description = "The store's team workload dashboard", body = TeamWorkloadResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller lacks a chat-management role on this store's team", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_team_workload_handler(
    actor: Authorized<UseMessaging>,
    query: web::Query<StoreIdQuery>,
    uc: web::Data<Arc<GetTeamWorkload>>,
) -> Result<web::Json<TeamWorkloadResponse>, ApiError> {
    let store_id = query.store_id()?;
    let members = uc.execute(store_id, actor.user_id()).await?;
    Ok(web::Json(members.into()))
}

/// Set the caller's availability for new chat assignments in one store.
///
/// Requires `use_messaging`, and the caller must be a member of the store's
/// team (any role).
#[utoipa::path(
    post,
    path = "/v1/messaging/team/availability",
    tag = tags::CHAT,
    request_body = UpdateChatAvailabilityRequest,
    responses(
        (status = 200, description = "Availability updated", body = DoneResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 422, description = "The caller is not a member of this store's team", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn update_chat_availability_handler(
    actor: Authorized<UseMessaging>,
    body: ValidatedJson<UpdateChatAvailabilityRequest>,
    uc: web::Data<Arc<UpdateChatAvailability>>,
) -> Result<web::Json<DoneResponse>, ApiError> {
    let req = body.into_inner();
    let store_id =
        kudicall_common::StoreId::from_uuid(req.store_id.parse::<Uuid>().map_err(|_| {
            ApiError::validation(vec![crate::error::FieldError {
                field: "store_id".to_string(),
                message: "must be a valid UUID".to_string(),
            }])
        })?);
    uc.execute(store_id, actor.user_id(), req.is_available)
        .await?;
    Ok(web::Json(DoneResponse { done: true }))
}

// ── Location sharing ─────────────────────────────────────────────────────

/// Start sharing your live location with another user.
///
/// Requires `use_messaging`. The recipient must be a real user; if
/// `conversation_id` is given, the caller must already be a participant of
/// it.
#[utoipa::path(
    post,
    path = "/v1/messaging/location/start",
    tag = tags::CHAT,
    request_body = StartLocationSharingRequest,
    responses(
        (status = 201, description = "The started session", body = LocationSharingSessionResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "The recipient does not exist, or the caller is not a participant of the given conversation", body = ApiError),
        (status = 422, description = "Invalid field value, or sharing with yourself", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn start_location_sharing_handler(
    actor: Authorized<UseMessaging>,
    body: ValidatedJson<StartLocationSharingRequest>,
    uc: web::Data<Arc<StartLocationSharing>>,
) -> Result<web::Json<LocationSharingSessionResponse>, ApiError> {
    let cmd = to_start_location_sharing_command(body.into_inner(), actor.user_id())?;
    let session = uc.execute(cmd).await?;
    Ok(web::Json(session.into()))
}

/// Stop a location-sharing session.
///
/// Requires `use_messaging`. The caller must be the session's sharer.
#[utoipa::path(
    post,
    path = "/v1/messaging/location/{session_id}/stop",
    tag = tags::CHAT,
    params(("session_id" = String, Path, description = "The session's id")),
    responses(
        (status = 200, description = "The stopped session", body = LocationSharingSessionResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such session, or the caller is not its sharer", body = ApiError),
        (status = 409, description = "Already ended", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn stop_location_sharing_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    uc: web::Data<Arc<StopLocationSharing>>,
) -> Result<web::Json<LocationSharingSessionResponse>, ApiError> {
    let session_id = LocationSharingSessionId::from_uuid(path.into_inner());
    let session = uc
        .execute(StopLocationSharingCommand {
            session_id,
            sharer_id: actor.user_id(),
        })
        .await?;
    Ok(web::Json(session.into()))
}

/// Pause a location-sharing session.
///
/// Requires `use_messaging`. The caller must be the session's sharer.
#[utoipa::path(
    post,
    path = "/v1/messaging/location/{session_id}/pause",
    tag = tags::CHAT,
    params(("session_id" = String, Path, description = "The session's id")),
    responses(
        (status = 200, description = "The paused session", body = LocationSharingSessionResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such session, or the caller is not its sharer", body = ApiError),
        (status = 409, description = "Not currently active", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn pause_location_sharing_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    uc: web::Data<Arc<PauseLocationSharing>>,
) -> Result<web::Json<LocationSharingSessionResponse>, ApiError> {
    let session_id = LocationSharingSessionId::from_uuid(path.into_inner());
    let session = uc
        .execute(PauseLocationSharingCommand {
            session_id,
            sharer_id: actor.user_id(),
        })
        .await?;
    Ok(web::Json(session.into()))
}

/// Resume a paused location-sharing session.
///
/// Requires `use_messaging`. The caller must be the session's sharer.
#[utoipa::path(
    post,
    path = "/v1/messaging/location/{session_id}/resume",
    tag = tags::CHAT,
    params(("session_id" = String, Path, description = "The session's id")),
    responses(
        (status = 200, description = "The resumed session", body = LocationSharingSessionResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such session, or the caller is not its sharer", body = ApiError),
        (status = 409, description = "Not currently paused, or the session has expired", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn resume_location_sharing_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    uc: web::Data<Arc<ResumeLocationSharing>>,
) -> Result<web::Json<LocationSharingSessionResponse>, ApiError> {
    let session_id = LocationSharingSessionId::from_uuid(path.into_inner());
    let session = uc
        .execute(ResumeLocationSharingCommand {
            session_id,
            sharer_id: actor.user_id(),
        })
        .await?;
    Ok(web::Json(session.into()))
}

/// List the caller's currently active location-sharing sessions, as either
/// sharer or recipient.
///
/// Requires `use_messaging`. Self-scoped — no separate authorization check.
#[utoipa::path(
    get,
    path = "/v1/messaging/location/sessions",
    tag = tags::CHAT,
    responses(
        (status = 200, description = "The caller's active sessions", body = LocationSessionListResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_active_location_sessions_handler(
    actor: Authorized<UseMessaging>,
    uc: web::Data<Arc<GetActiveLocationSessions>>,
) -> Result<web::Json<LocationSessionListResponse>, ApiError> {
    let sessions = uc.execute(actor.user_id()).await?;
    Ok(web::Json(sessions.into()))
}

/// Post a new coordinate to an active location-sharing session.
///
/// Requires `use_messaging`. The caller must be the session's sharer.
#[utoipa::path(
    post,
    path = "/v1/messaging/location/{session_id}/update",
    tag = tags::CHAT,
    params(("session_id" = String, Path, description = "The session's id")),
    request_body = SendLocationUpdateRequest,
    responses(
        (status = 201, description = "The posted update", body = LocationUpdateResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such session, or the caller is not its sharer", body = ApiError),
        (status = 409, description = "Not currently active, or the session has expired", body = ApiError),
        (status = 422, description = "Latitude/longitude out of range", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn send_location_update_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    body: ValidatedJson<SendLocationUpdateRequest>,
    uc: web::Data<Arc<SendLocationUpdate>>,
) -> Result<web::Json<LocationUpdateResponse>, ApiError> {
    let session_id = LocationSharingSessionId::from_uuid(path.into_inner());
    let cmd = to_send_location_update_command(body.into_inner(), session_id, actor.user_id());
    let update = uc.execute(cmd).await?;
    Ok(web::Json(update.into()))
}

/// Read a location-sharing session's posted coordinate trail.
///
/// Requires `use_messaging`. The caller must be the session's sharer or
/// recipient.
#[utoipa::path(
    get,
    path = "/v1/messaging/location/{session_id}/history",
    tag = tags::CHAT,
    params(("session_id" = String, Path, description = "The session's id")),
    responses(
        (status = 200, description = "The session's coordinate trail", body = LocationHistoryResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such session, or the caller is not a participant", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_location_history_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    uc: web::Data<Arc<GetLocationHistory>>,
) -> Result<web::Json<LocationHistoryResponse>, ApiError> {
    let session_id = LocationSharingSessionId::from_uuid(path.into_inner());
    let updates = uc.execute(session_id, actor.user_id()).await?;
    Ok(web::Json(updates.into()))
}

// ── Instant product offers ───────────────────────────────────────────────

/// Send a one-off product offer into a chat conversation, on behalf of a
/// store your team is a member of.
///
/// Requires `use_messaging`. The recipient is notified over the realtime
/// channel; unlike a regular chat message, the offer is not persisted as a
/// `Message` row.
#[utoipa::path(
    post,
    path = "/v1/messaging/instant-products",
    tag = tags::CHAT,
    request_body = SendInstantProductOfferRequest,
    responses(
        (status = 201, description = "The sent offer", body = InstantProductOfferResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "The caller is not a participant of the conversation", body = ApiError),
        (status = 422, description = "Invalid field value, or the caller is not a member of the store's team", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn send_instant_product_offer_handler(
    actor: Authorized<UseMessaging>,
    body: ValidatedJson<SendInstantProductOfferRequest>,
    uc: web::Data<Arc<SendInstantProductOffer>>,
) -> Result<web::Json<InstantProductOfferResponse>, ApiError> {
    let cmd = to_send_instant_product_offer_command(body.into_inner(), actor.user_id())?;
    let offer = uc.execute(cmd).await?;
    Ok(web::Json(offer.into()))
}

/// Read one instant-product offer.
///
/// Requires `use_messaging`. The caller must be a participant of its
/// conversation.
#[utoipa::path(
    get,
    path = "/v1/messaging/instant-products/{offer_id}",
    tag = tags::CHAT,
    params(("offer_id" = String, Path, description = "The offer's id")),
    responses(
        (status = 200, description = "The offer", body = InstantProductOfferResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such offer, or the caller is not a participant", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_instant_product_offer_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    uc: web::Data<Arc<GetInstantProductOffer>>,
) -> Result<web::Json<InstantProductOfferResponse>, ApiError> {
    let offer_id = InstantProductOfferId::from_uuid(path.into_inner());
    let offer = uc.execute(offer_id, actor.user_id()).await?;
    Ok(web::Json(offer.into()))
}

/// Accept or decline an instant-product offer.
///
/// Requires `use_messaging`. The caller must be a participant of the
/// offer's conversation, other than its sender.
#[utoipa::path(
    post,
    path = "/v1/messaging/instant-products/{offer_id}/respond",
    tag = tags::CHAT,
    params(("offer_id" = String, Path, description = "The offer's id")),
    request_body = RespondToInstantProductOfferRequest,
    responses(
        (status = 200, description = "The updated offer", body = InstantProductOfferResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such offer, the caller is not a participant, or the caller is its own sender", body = ApiError),
        (status = 409, description = "Already responded to", body = ApiError),
        (status = 422, description = "Invalid action value", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn respond_to_instant_product_offer_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    body: ValidatedJson<RespondToInstantProductOfferRequest>,
    uc: web::Data<Arc<RespondToInstantProductOffer>>,
) -> Result<web::Json<InstantProductOfferResponse>, ApiError> {
    let offer_id = InstantProductOfferId::from_uuid(path.into_inner());
    let cmd =
        to_respond_to_instant_product_offer_command(body.into_inner(), offer_id, actor.user_id());
    let offer = uc.execute(cmd).await?;
    Ok(web::Json(offer.into()))
}

/// Save an instant-product offer as a permanent catalog product.
///
/// Requires `use_messaging`. The caller must be a member of the offer's
/// store team. Idempotent — converting an already-saved offer returns the
/// existing product id without creating a duplicate.
#[utoipa::path(
    post,
    path = "/v1/messaging/instant-products/{offer_id}/convert",
    tag = tags::CHAT,
    params(("offer_id" = String, Path, description = "The offer's id")),
    responses(
        (status = 200, description = "The catalog product it was saved as", body = ConvertedProductResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller is not a member of the offer's store team", body = ApiError),
        (status = 404, description = "No such offer", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn convert_instant_product_offer_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    uc: web::Data<Arc<ConvertInstantProductOffer>>,
) -> Result<web::Json<ConvertedProductResponse>, ApiError> {
    let offer_id = InstantProductOfferId::from_uuid(path.into_inner());
    let product_id = uc.execute(offer_id, actor.user_id()).await?;
    Ok(web::Json(ConvertedProductResponse {
        product_id: product_id.to_string(),
    }))
}

/// Record that an accepted instant-product offer led to a completed sale.
///
/// Requires `use_messaging`. The caller must be a member of the offer's
/// store team, and the offer must already be accepted. Bookkeeping only —
/// no money moves here; the sale's own order/escrow flow already recorded
/// that.
#[utoipa::path(
    post,
    path = "/v1/messaging/instant-products/{offer_id}/mark-converted",
    tag = tags::CHAT,
    params(("offer_id" = String, Path, description = "The offer's id")),
    request_body = MarkInstantProductOfferConvertedRequest,
    responses(
        (status = 200, description = "The updated offer", body = InstantProductOfferResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller is not a member of the offer's store team", body = ApiError),
        (status = 404, description = "No such offer", body = ApiError),
        (status = 409, description = "The offer has not been accepted", body = ApiError),
        (status = 422, description = "Invalid field value", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn mark_instant_product_offer_converted_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    body: ValidatedJson<MarkInstantProductOfferConvertedRequest>,
    uc: web::Data<Arc<MarkInstantProductOfferConverted>>,
) -> Result<web::Json<InstantProductOfferResponse>, ApiError> {
    let offer_id = InstantProductOfferId::from_uuid(path.into_inner());
    let cmd = to_mark_instant_product_offer_converted_command(
        body.into_inner(),
        offer_id,
        actor.user_id(),
    )?;
    let offer = uc.execute(cmd).await?;
    Ok(web::Json(offer.into()))
}

// ── Instant service offers ───────────────────────────────────────────────

/// Send a one-off service offer into a chat conversation, on behalf of a
/// store your team is a member of.
///
/// Requires `use_messaging`. Mirrors
/// [`send_instant_product_offer_handler`].
#[utoipa::path(
    post,
    path = "/v1/messaging/instant-services",
    tag = tags::CHAT,
    request_body = SendInstantServiceOfferRequest,
    responses(
        (status = 201, description = "The sent offer", body = InstantServiceOfferResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "The caller is not a participant of the conversation", body = ApiError),
        (status = 422, description = "Invalid field value, or the caller is not a member of the store's team", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn send_instant_service_offer_handler(
    actor: Authorized<UseMessaging>,
    body: ValidatedJson<SendInstantServiceOfferRequest>,
    uc: web::Data<Arc<SendInstantServiceOffer>>,
) -> Result<web::Json<InstantServiceOfferResponse>, ApiError> {
    let cmd = to_send_instant_service_offer_command(body.into_inner(), actor.user_id())?;
    let offer = uc.execute(cmd).await?;
    Ok(web::Json(offer.into()))
}

/// Read one instant-service offer.
///
/// Requires `use_messaging`. The caller must be a participant of its
/// conversation.
#[utoipa::path(
    get,
    path = "/v1/messaging/instant-services/{offer_id}",
    tag = tags::CHAT,
    params(("offer_id" = String, Path, description = "The offer's id")),
    responses(
        (status = 200, description = "The offer", body = InstantServiceOfferResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such offer, or the caller is not a participant", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_instant_service_offer_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    uc: web::Data<Arc<GetInstantServiceOffer>>,
) -> Result<web::Json<InstantServiceOfferResponse>, ApiError> {
    let offer_id = InstantServiceOfferId::from_uuid(path.into_inner());
    let offer = uc.execute(offer_id, actor.user_id()).await?;
    Ok(web::Json(offer.into()))
}

/// Accept or decline an instant-service offer.
///
/// Requires `use_messaging`. The caller must be a participant of the
/// offer's conversation, other than its sender.
#[utoipa::path(
    post,
    path = "/v1/messaging/instant-services/{offer_id}/respond",
    tag = tags::CHAT,
    params(("offer_id" = String, Path, description = "The offer's id")),
    request_body = RespondToInstantServiceOfferRequest,
    responses(
        (status = 200, description = "The updated offer", body = InstantServiceOfferResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such offer, the caller is not a participant, or the caller is its own sender", body = ApiError),
        (status = 409, description = "Already responded to", body = ApiError),
        (status = 422, description = "Invalid action value", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn respond_to_instant_service_offer_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    body: ValidatedJson<RespondToInstantServiceOfferRequest>,
    uc: web::Data<Arc<RespondToInstantServiceOffer>>,
) -> Result<web::Json<InstantServiceOfferResponse>, ApiError> {
    let offer_id = InstantServiceOfferId::from_uuid(path.into_inner());
    let cmd =
        to_respond_to_instant_service_offer_command(body.into_inner(), offer_id, actor.user_id());
    let offer = uc.execute(cmd).await?;
    Ok(web::Json(offer.into()))
}

// ── Chat requests ─────────────────────────────────────────────────────────

/// Start a keyword or store-category chat request, broadcasting it to
/// candidate vendors — or, if the caller already has an active request for
/// the same keyword/category, append this message to it instead.
///
/// Requires `use_messaging`. Provide exactly one of `keyword_id` and
/// `category_id`.
#[utoipa::path(
    post,
    path = "/v1/messaging/chat-requests",
    tag = tags::CHAT,
    request_body = StartChatRequestRequest,
    responses(
        (status = 201, description = "The request, new or appended to", body = StartChatRequestResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 422, description = "Neither or both of keyword_id/category_id were given, or an invalid field value", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn start_chat_request_handler(
    actor: Authorized<UseMessaging>,
    body: ValidatedJson<StartChatRequestRequest>,
    uc: web::Data<Arc<StartChatRequest>>,
) -> Result<web::Json<StartChatRequestResponse>, ApiError> {
    let cmd = to_start_chat_request_command(body.into_inner(), actor.user_id())?;
    let outcome = uc.execute(cmd).await?;
    Ok(web::Json(outcome.into()))
}

/// List the caller's own pending chat requests.
///
/// Requires `use_messaging`. Self-scoped — no separate authorization check.
#[utoipa::path(
    get,
    path = "/v1/messaging/chat-requests/mine",
    tag = tags::CHAT,
    responses(
        (status = 200, description = "The caller's pending requests", body = ListChatRequestsResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_my_chat_requests_handler(
    actor: Authorized<UseMessaging>,
    uc: web::Data<Arc<ListMyChatRequests>>,
) -> Result<web::Json<ListChatRequestsResponse>, ApiError> {
    let requests = uc.execute(actor.user_id()).await?;
    Ok(web::Json(requests.into()))
}

/// List pending chat requests targeting any store the caller owns or is a
/// team member of — the preferred vendor-side view.
///
/// Requires `use_messaging`. Self-scoped — no separate authorization check.
#[utoipa::path(
    get,
    path = "/v1/messaging/chat-requests/incoming",
    tag = tags::CHAT,
    responses(
        (status = 200, description = "Requests targeting the caller's stores", body = ListChatRequestsResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_incoming_chat_requests_handler(
    actor: Authorized<UseMessaging>,
    uc: web::Data<Arc<ListIncomingChatRequests>>,
) -> Result<web::Json<ListChatRequestsResponse>, ApiError> {
    let requests = uc.execute(actor.user_id()).await?;
    Ok(web::Json(requests.into()))
}

/// List pending chat requests targeting one specific store.
///
/// Requires `use_messaging`, and the caller must be a member of the
/// store's team (any role — accepting a request is a normal staff action).
#[utoipa::path(
    get,
    path = "/v1/messaging/chat-requests/stores/{store_id}",
    tag = tags::CHAT,
    params(("store_id" = String, Path, description = "The store's id")),
    responses(
        (status = 200, description = "Requests targeting this store", body = ListChatRequestsResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller is not a member of the store's team", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn list_store_chat_requests_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    uc: web::Data<Arc<ListStoreChatRequests>>,
) -> Result<web::Json<ListChatRequestsResponse>, ApiError> {
    let store_id = StoreId::from_uuid(path.into_inner());
    let requests = uc.execute(store_id, actor.user_id()).await?;
    Ok(web::Json(requests.into()))
}

/// Accept a chat request on behalf of one of the caller's stores, opening a
/// real conversation and sending the vendor's first reply.
///
/// Requires `use_messaging`, and the caller must be a member of the
/// accepting store's team.
#[utoipa::path(
    post,
    path = "/v1/messaging/chat-requests/{request_id}/accept",
    tag = tags::CHAT,
    params(("request_id" = String, Path, description = "The request's id")),
    request_body = AcceptChatRequestRequest,
    responses(
        (status = 200, description = "The opened conversation and first message", body = AcceptChatRequestResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller is not a member of the store's team", body = ApiError),
        (status = 422, description = "The request is no longer pending, or this store was never one of its targets", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn accept_chat_request_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    body: ValidatedJson<AcceptChatRequestRequest>,
    uc: web::Data<Arc<AcceptChatRequest>>,
) -> Result<web::Json<AcceptChatRequestResponse>, ApiError> {
    let request_id = ChatRequestId::from_uuid(path.into_inner());
    let cmd = to_accept_chat_request_command(body.into_inner(), request_id, actor.user_id())?;
    let outcome = uc.execute(cmd).await?;
    Ok(web::Json(outcome.into()))
}

/// Decline a chat request on behalf of one of the caller's stores.
///
/// Requires `use_messaging`, and the caller must be a member of the
/// declining store's team.
#[utoipa::path(
    post,
    path = "/v1/messaging/chat-requests/{request_id}/decline",
    tag = tags::CHAT,
    params(("request_id" = String, Path, description = "The request's id")),
    request_body = DeclineChatRequestRequest,
    responses(
        (status = 200, description = "The request was declined", body = DoneResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The caller is not a member of the store's team", body = ApiError),
        (status = 422, description = "This store was never targeted, or has already responded", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn decline_chat_request_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    body: ValidatedJson<DeclineChatRequestRequest>,
    uc: web::Data<Arc<DeclineChatRequest>>,
) -> Result<web::Json<DoneResponse>, ApiError> {
    let request_id = ChatRequestId::from_uuid(path.into_inner());
    let store_id = to_decline_chat_request_store_id(&body.0)?;
    uc.execute(request_id, store_id, actor.user_id()).await?;
    Ok(web::Json(DoneResponse { done: true }))
}

/// Read a chat request's pre-conversation messages.
///
/// Requires `use_messaging`. Authorized for the request's own customer, or
/// a team member of any of its targeted stores.
#[utoipa::path(
    get,
    path = "/v1/messaging/chat-requests/{request_id}/messages",
    tag = tags::CHAT,
    params(("request_id" = String, Path, description = "The request's id")),
    responses(
        (status = 200, description = "The request's messages", body = ListChatRequestMessagesResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such request, or the caller is not its customer or a targeted vendor", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_chat_request_messages_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    uc: web::Data<Arc<GetChatRequestMessages>>,
) -> Result<web::Json<ListChatRequestMessagesResponse>, ApiError> {
    let request_id = ChatRequestId::from_uuid(path.into_inner());
    let messages = uc.execute(request_id, actor.user_id()).await?;
    Ok(web::Json(messages.into()))
}

/// Add a follow-up message to the caller's own pending chat request.
///
/// Requires `use_messaging`. Only the requesting customer may post here;
/// a vendor's first reply happens through the accept endpoint instead.
#[utoipa::path(
    post,
    path = "/v1/messaging/chat-requests/{request_id}/messages",
    tag = tags::CHAT,
    params(("request_id" = String, Path, description = "The request's id")),
    request_body = AddChatRequestMessageRequest,
    responses(
        (status = 201, description = "The new message", body = ChatRequestMessageResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 404, description = "No such request, not the caller's own, no longer pending, or expired", body = ApiError),
        (status = 422, description = "Empty or too-long message text", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn add_chat_request_message_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    body: ValidatedJson<AddChatRequestMessageRequest>,
    uc: web::Data<Arc<AddChatRequestMessage>>,
) -> Result<web::Json<ChatRequestMessageResponse>, ApiError> {
    let request_id = ChatRequestId::from_uuid(path.into_inner());
    let message = uc
        .execute(request_id, actor.user_id(), &body.0.message_text)
        .await?;
    Ok(web::Json(message.into()))
}

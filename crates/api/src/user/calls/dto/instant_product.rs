//! Wire contracts for call-context instant-product offers.

use actix_web::body::BoxBody;
use actix_web::{HttpRequest, HttpResponse, Responder};
use kudicall_app::messaging::instant_product::SendCallInstantProductCommand;
use kudicall_common::{MessageId, ProductId, UserId};
use kudicall_domain::messaging::{CallInstantProductOffer, InstantProductOfferStatus};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use uuid::Uuid;
use validator::Validate;

/// Present an existing catalog product to another participant in a call.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct SendCallInstantProductRequest {
    /// Call UUID or signaling channel identifier.
    #[schema(example = "7873d23e-5ea7-4af0-a183-58c05710d5d8")]
    #[validate(length(min = 1, max = 255))]
    pub call_id: String,
    /// Participant who should receive the offer.
    #[schema(example = "c3406b84-53a2-4a0e-9be0-df2fc1384fc4", value_type = String)]
    pub recipient_id: Uuid,
    /// Existing active product in the sender's store catalog.
    #[schema(example = "27b3266d-8e7e-41a4-a0f6-9c578e94c19e", value_type = String)]
    pub product_id: Uuid,
}

impl SendCallInstantProductRequest {
    /// Convert the validated request and trusted actor into an app command.
    pub fn into_command(self, actor: UserId) -> SendCallInstantProductCommand {
        SendCallInstantProductCommand {
            actor,
            call: self.call_id,
            recipient_id: UserId::from_uuid(self.recipient_id),
            product_id: ProductId::from_uuid(self.product_id),
        }
    }
}

/// Recipient action for an offer.
#[derive(Debug, Clone, Copy, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum InstantProductResponseAction {
    /// Accept the offer.
    Accept,
    /// Decline the offer.
    Decline,
}

impl From<InstantProductResponseAction> for InstantProductOfferStatus {
    fn from(value: InstantProductResponseAction) -> Self {
        match value {
            InstantProductResponseAction::Accept => Self::Accepted,
            InstantProductResponseAction::Decline => Self::Declined,
        }
    }
}

/// Respond to a pending offer.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct RespondToInstantProductRequest {
    /// Accept or decline.
    #[schema(example = "accept")]
    pub action: InstantProductResponseAction,
    /// Optional explanation visible to the sender.
    #[schema(example = "Please add two units")]
    #[validate(length(max = 1000))]
    pub note: Option<String>,
}

/// Instant-product offer lifecycle returned to call participants.
#[derive(Debug, Serialize, ToSchema)]
pub struct CallInstantProductOfferResponse {
    /// Client-facing offer/message handle.
    #[schema(value_type = String)]
    pub message_id: Uuid,
    /// Call row associated with a call-context offer.
    #[schema(value_type = Option<String>)]
    pub call_id: Option<Uuid>,
    /// Store whose product was offered.
    #[schema(value_type = String)]
    pub store_id: Uuid,
    /// Catalog product offered.
    #[schema(value_type = String)]
    pub product_id: Uuid,
    /// User who sent the offer.
    #[schema(value_type = String)]
    pub sender_id: Uuid,
    /// User allowed to respond.
    #[schema(value_type = String)]
    pub recipient_id: Uuid,
    /// `pending`, `accepted`, or `declined`.
    #[schema(example = "pending")]
    pub status: String,
    /// Optional recipient explanation.
    pub response_note: Option<String>,
    /// Response time, when terminal.
    pub responded_at: Option<String>,
    /// Creation time.
    pub created_at: String,
}

impl From<CallInstantProductOffer> for CallInstantProductOfferResponse {
    fn from(offer: CallInstantProductOffer) -> Self {
        let call_id = match offer.context {
            kudicall_domain::messaging::InstantProductContext::Call(id) => Some(id.as_uuid()),
            kudicall_domain::messaging::InstantProductContext::Conversation(_) => None,
        };
        Self {
            message_id: offer.message_id.as_uuid(),
            call_id,
            store_id: offer.store_id.as_uuid(),
            product_id: offer.product_id.as_uuid(),
            sender_id: offer.sender_id.as_uuid(),
            recipient_id: offer.recipient_id.as_uuid(),
            status: offer.status.as_str().to_string(),
            response_note: offer.response_note,
            responded_at: offer.responded_at.map(|value| value.to_rfc3339()),
            created_at: offer.created_at.to_rfc3339(),
        }
    }
}

impl Responder for CallInstantProductOfferResponse {
    type Body = BoxBody;

    fn respond_to(self, _: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Ok().json(self)
    }
}

/// Parse a message UUID from a route parameter.
pub fn message_id(id: Uuid) -> MessageId {
    MessageId::from_uuid(id)
}

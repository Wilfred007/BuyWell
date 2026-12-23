//! Typed retained product cards; client snapshots are never accepted.

use std::sync::Arc;

use actix_web::web;
use kudicall_app::messaging::product_cards::ProductCards;
use kudicall_common::{ConversationId, MessageId, ProductId};
use kudicall_domain::messaging::ProductCardKind;
use serde::Deserialize;
use utoipa::ToSchema;
use uuid::Uuid;
use validator::Validate;

use super::dto::{MessageResponse, MessageSent};
use crate::authz::{Authorized, UseMessaging};
use crate::error::ApiError;
use crate::extractor::ValidatedJson;
use crate::openapi::tags;

/// Identity of an existing catalog product; all card fields come from storage.
#[derive(Debug, Deserialize, Validate, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct ProductCardRequest {
    /// Product to share, or product already in the authenticated buyer's cart.
    #[schema(value_type = String, format = "uuid")]
    pub product_id: Uuid,
}

/// An explicit request to synchronize from the sender's server-side cart.
#[derive(Debug, Deserialize, Validate, ToSchema)]
#[serde(deny_unknown_fields)]
pub struct SyncCartCardRequest {}

/// Shares a catalog product as a retained vendor card.
#[utoipa::path(
    post, path = "/v1/messaging/conversations/{id}/shared-products", tag = tags::CHAT,
    params(("id" = String, Path, description = "Direct conversation with this product's store")),
    request_body = ProductCardRequest,
    responses(
        (status = 201, description = "Retained catalog snapshot", body = MessageResponse),
        (status = 400, description = "Malformed IDs, JSON or unknown fields", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Product belongs to a different store", body = ApiError),
        (status = 404, description = "Conversation invisible or product missing", body = ApiError),
        (status = 422, description = "Invalid conversation, membership, or inactive catalog", body = ApiError),
        (status = 500, description = "Persistence unavailable", body = ApiError)
    ), security(("bearer_auth" = []))
)]
pub async fn share_product_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    body: ValidatedJson<ProductCardRequest>,
    uc: web::Data<Arc<ProductCards>>,
) -> Result<MessageSent, ApiError> {
    let detail = uc
        .send(
            ConversationId::from_uuid(path.into_inner()),
            actor.user_id(),
            ProductId::from_uuid(body.into_inner().product_id),
            ProductCardKind::SharedProduct,
        )
        .await?;
    Ok(MessageSent(MessageResponse::try_from(detail)?))
}

/// Shares an item from the authenticated customer's cart as a retained card.
#[utoipa::path(
    post, path = "/v1/messaging/conversations/{id}/cart-products", tag = tags::CHAT,
    params(("id" = String, Path, description = "Direct conversation with this product's store")),
    request_body = ProductCardRequest,
    responses(
        (status = 201, description = "Retained catalog and cart snapshot", body = MessageResponse),
        (status = 400, description = "Malformed IDs, JSON or unknown fields", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Product belongs to a different store", body = ApiError),
        (status = 404, description = "Conversation, product or cart item missing", body = ApiError),
        (status = 422, description = "Invalid conversation, merchant relation, or inactive catalog", body = ApiError),
        (status = 500, description = "Persistence unavailable", body = ApiError)
    ), security(("bearer_auth" = []))
)]
pub async fn share_cart_product_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    body: ValidatedJson<ProductCardRequest>,
    uc: web::Data<Arc<ProductCards>>,
) -> Result<MessageSent, ApiError> {
    let detail = uc
        .send(
            ConversationId::from_uuid(path.into_inner()),
            actor.user_id(),
            ProductId::from_uuid(body.into_inner().product_id),
            ProductCardKind::CartProduct,
        )
        .await?;
    Ok(MessageSent(MessageResponse::try_from(detail)?))
}

/// Reconciles quantity, price and removal from the sender's canonical cart.
#[utoipa::path(
    post, path = "/v1/messaging/messages/{id}/cart-sync", tag = tags::CHAT,
    params(("id" = String, Path, description = "Sender-owned cart-card message")),
    request_body = SyncCartCardRequest,
    responses(
        (status = 200, description = "Updated card; previous snapshot retained", body = MessageResponse),
        (status = 400, description = "Malformed IDs, JSON or unknown fields", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Store authority changed", body = ApiError),
        (status = 404, description = "Message invisible, not sender-owned, or catalog missing", body = ApiError),
        (status = 409, description = "Message deleted", body = ApiError),
        (status = 422, description = "Not a cart card or invalid current catalog state", body = ApiError),
        (status = 500, description = "Persistence unavailable", body = ApiError)
    ), security(("bearer_auth" = []))
)]
pub async fn sync_cart_product_handler(
    actor: Authorized<UseMessaging>,
    path: web::Path<Uuid>,
    _body: ValidatedJson<SyncCartCardRequest>,
    uc: web::Data<Arc<ProductCards>>,
) -> Result<web::Json<MessageResponse>, ApiError> {
    let detail = uc
        .sync_cart(MessageId::from_uuid(path.into_inner()), actor.user_id())
        .await?;
    Ok(web::Json(MessageResponse::try_from(detail)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn requests_reject_forged_snapshots_and_sender_fields() {
        let id = Uuid::new_v4();
        for field in [
            "sender_id",
            "price",
            "quantity",
            "store_id",
            "product_name",
            "custom_payload",
        ] {
            let input = serde_json::json!({"product_id":id,(field):"forged"});
            assert!(serde_json::from_value::<ProductCardRequest>(input).is_err());
        }
        assert!(
            serde_json::from_value::<ProductCardRequest>(serde_json::json!({"product_id":id}))
                .is_ok()
        );
        assert!(serde_json::from_value::<SyncCartCardRequest>(serde_json::json!({})).is_ok());
        assert!(
            serde_json::from_value::<SyncCartCardRequest>(serde_json::json!({"quantity":999}))
                .is_err()
        );
    }
}

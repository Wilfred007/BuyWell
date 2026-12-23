//! HTTP handlers for call-context instant-product offers.

use std::sync::Arc;

use actix_web::web;
use kudicall_app::messaging::instant_product::{
    GetCallInstantProductOffer, RespondToCallInstantProductOffer, SendCallInstantProduct,
};

use crate::authz::{Authorized, UseCalls};
use crate::error::ApiError;
use crate::extractor::ValidatedJson;
use crate::openapi::tags;
use crate::user::calls::dto::{
    message_id, CallInstantProductOfferResponse, RespondToInstantProductRequest,
    SendCallInstantProductRequest,
};

/// Present a catalog product to another participant during a live call.
#[utoipa::path(
    post,
    path = "/v1/calls/messages/instant-product",
    tag = tags::CALLS,
    request_body = SendCallInstantProductRequest,
    responses(
        (status = 200, description = "A pending product offer was created", body = CallInstantProductOfferResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The actor cannot offer this product in this call", body = ApiError),
        (status = 404, description = "The call or product does not exist", body = ApiError),
        (status = 409, description = "The call is already terminal", body = ApiError),
        (status = 422, description = "The request failed validation", body = ApiError),
        (status = 500, description = "Offer persistence failed", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn send_call_instant_product_handler(
    actor: Authorized<UseCalls>,
    body: ValidatedJson<SendCallInstantProductRequest>,
    uc: web::Data<Arc<SendCallInstantProduct>>,
) -> Result<CallInstantProductOfferResponse, ApiError> {
    Ok(uc
        .execute(body.into_inner().into_command(actor.user_id()))
        .await?
        .into())
}

/// Read a product offer when the actor sent or received it.
#[utoipa::path(
    get,
    path = "/v1/calls/messages/{message_id}/instant-product",
    tag = tags::CALLS,
    params(("message_id" = String, Path, description = "Offer message UUID")),
    responses(
        (status = 200, description = "The product offer", body = CallInstantProductOfferResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "The actor did not send or receive this offer", body = ApiError),
        (status = 404, description = "No such offer", body = ApiError),
        (status = 500, description = "Offer lookup failed", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn get_instant_product_handler(
    actor: Authorized<UseCalls>,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<GetCallInstantProductOffer>>,
) -> Result<CallInstantProductOfferResponse, ApiError> {
    Ok(uc
        .execute(actor.user_id(), message_id(path.into_inner()))
        .await?
        .into())
}

/// Accept or decline a pending product offer as its recipient.
#[utoipa::path(
    post,
    path = "/v1/calls/messages/{message_id}/respond",
    tag = tags::CALLS,
    params(("message_id" = String, Path, description = "Offer message UUID")),
    request_body = RespondToInstantProductRequest,
    responses(
        (status = 200, description = "The recipient response was recorded", body = CallInstantProductOfferResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Only the named recipient may respond", body = ApiError),
        (status = 404, description = "No such offer", body = ApiError),
        (status = 409, description = "The offer was already answered", body = ApiError),
        (status = 422, description = "The response failed validation", body = ApiError),
        (status = 500, description = "Offer persistence failed", body = ApiError),
    ),
    security(("bearer_auth" = [])),
)]
pub async fn respond_to_instant_product_handler(
    actor: Authorized<UseCalls>,
    path: web::Path<uuid::Uuid>,
    body: ValidatedJson<RespondToInstantProductRequest>,
    uc: web::Data<Arc<RespondToCallInstantProductOffer>>,
) -> Result<CallInstantProductOfferResponse, ApiError> {
    let request = body.into_inner();
    Ok(uc
        .execute(
            actor.user_id(),
            message_id(path.into_inner()),
            request.action.into(),
            request.note,
        )
        .await?
        .into())
}

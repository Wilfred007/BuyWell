//! Authenticated submission and customer-scoped reads for service quotes.

use std::sync::Arc;

use actix_web::web;
use kudicall_app::commerce::{list_my_quotes::ListMyQuotes, submit_quote::SubmitQuote};
use kudicall_common::ServiceId;

use super::quote_dto::{ServiceQuoteListResponse, ServiceQuoteResponse, SubmitQuoteRequest};
use crate::authz::{Authorized, ManageStore, UseCatalog};
use crate::error::ApiError;
use crate::extractor::ValidatedJson;
use crate::openapi::tags;

/// Submit or replace a quote for a customer. The actor must manage this
/// service's store. Saves the quote, posts a direct-chat price notice, then
/// publishes QuoteReceived. A chat failure can follow durable persistence;
/// realtime delivery is best effort. Each submission posts one price notice.
#[utoipa::path(
    post, path = "/v1/services/{service_id}/quotes", tag = tags::CATALOG,
    params(("service_id" = String, Path, description = "Service to quote")),
    request_body = SubmitQuoteRequest,
    responses(
        (status = 200, description = "Saved quote, valid for 24 hours", body = ServiceQuoteResponse),
        (status = 400, description = "Malformed JSON or identifiers", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Seller permission or store manager role required", body = ApiError),
        (status = 404, description = "Service or customer not found", body = ApiError),
        (status = 422, description = "Invalid price or self-quote", body = ApiError),
        (status = 500, description = "Persistence or chat notice failed; the quote may already be saved", body = ApiError),
    ), security(("bearer_auth" = [])),
)]
pub async fn submit_quote_handler(
    actor: Authorized<ManageStore>,
    path: web::Path<uuid::Uuid>,
    body: ValidatedJson<SubmitQuoteRequest>,
    uc: web::Data<Arc<SubmitQuote>>,
) -> Result<ServiceQuoteResponse, ApiError> {
    let command = body
        .into_inner()
        .into_command(actor.user_id(), ServiceId::from_uuid(path.into_inner()))?;
    Ok(uc.execute(command).await?.into())
}

/// Read only the authenticated customer's active quotes, newest update first.
#[utoipa::path(
    get, path = "/v1/service-quotes", tag = tags::CATALOG,
    responses(
        (status = 200, description = "Caller's active quotes", body = ServiceQuoteListResponse),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Catalog permission required", body = ApiError),
        (status = 500, description = "Quote persistence unavailable", body = ApiError),
    ), security(("bearer_auth" = [])),
)]
pub async fn list_my_quotes_handler(
    actor: Authorized<UseCatalog>,
    uc: web::Data<Arc<ListMyQuotes>>,
) -> Result<ServiceQuoteListResponse, ApiError> {
    Ok(ServiceQuoteListResponse {
        quotes: uc
            .execute(actor.user_id())
            .await?
            .into_iter()
            .map(Into::into)
            .collect(),
    })
}

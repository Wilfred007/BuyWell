//! Authenticated customer dismissal of negotiated service quotes.

use crate::{
    authz::{Authorized, UseCatalog},
    error::ApiError,
    openapi::tags,
};
use actix_web::{body::BoxBody, web, HttpRequest, HttpResponse, Responder};
use kudicall_app::commerce::dismiss_quote::DismissQuote;
use kudicall_common::ServiceQuoteId;
use serde::Serialize;
use std::sync::Arc;
use utoipa::ToSchema;

/// Confirmation that the customer's quote is expired; no payment is performed.
#[derive(Debug, Serialize, ToSchema)]
pub struct QuoteDismissedResponse {
    /// True once the customer's quote is expired, including repeated dismissals.
    #[schema(example = true)]
    pub dismissed: bool,
}

impl Responder for QuoteDismissedResponse {
    type Body = BoxBody;
    fn respond_to(self, _: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Ok().json(self)
    }
}

/// Expire the authenticated customer's quote while retaining its negotiated record.
/// Service quotes are separate from product cart lines. Refetch quote lists after
/// success; repeated dismissal succeeds without renewing validity or charging money.
#[utoipa::path(
    delete, path = "/v1/service-quotes/{quote_id}", tag = tags::CATALOG,
    params(("quote_id" = String, Path, description = "Quote addressed to the authenticated customer")),
    responses(
        (status = 200, description = "Customer's quote expired", body = QuoteDismissedResponse),
        (status = 400, description = "Malformed quote identifier", body = ApiError),
        (status = 401, description = "Missing or invalid access token", body = ApiError),
        (status = 403, description = "Catalog permission required or quote unavailable to this customer", body = ApiError),
        (status = 500, description = "Quote persistence unavailable", body = ApiError),
    ), security(("bearer_auth" = [])),
)]
pub async fn dismiss_quote_handler(
    actor: Authorized<UseCatalog>,
    path: web::Path<uuid::Uuid>,
    uc: web::Data<Arc<DismissQuote>>,
) -> Result<QuoteDismissedResponse, ApiError> {
    uc.execute(
        actor.user_id(),
        ServiceQuoteId::from_uuid(path.into_inner()),
    )
    .await?;
    Ok(QuoteDismissedResponse { dismissed: true })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[actix_web::test]
    async fn dismissal_response_is_an_explicit_json_confirmation() {
        let request = actix_web::test::TestRequest::default().to_http_request();
        let response = QuoteDismissedResponse { dismissed: true }.respond_to(&request);
        assert_eq!(response.status(), actix_web::http::StatusCode::OK);
        let body = actix_web::body::to_bytes(response.into_body())
            .await
            .unwrap();
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
            serde_json::json!({"dismissed": true})
        );
    }
}

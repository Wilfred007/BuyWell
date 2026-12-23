//! Request extractors. `ValidatedJson` runs `serde` then `validator`, returning
//! an `ApiError` (422 on validation, 400 on malformed) so a handler never sees
//! an unvalidated DTO. The
//! `auth` submodule holds `AuthenticatedUser`, which verifies the bearer token.
//! `idempotency` holds `Idempotent`, which every money-mutating handler takes.

pub mod admin_auth;
pub mod auth;
pub mod idempotency;

pub use admin_auth::AuthenticatedAdmin;
pub use auth::AuthenticatedUser;
pub use idempotency::{Idempotent, IDEMPOTENCY_KEY_HEADER};

use crate::error::ApiError;
use actix_web::{web, FromRequest, HttpRequest};
use serde::de::DeserializeOwned;
use std::future::Future;
use std::pin::Pin;
use validator::Validate;

/// A JSON body that has passed both `serde` deserialisation and `validator`
/// validation. Handlers take `ValidatedJson<T>`, never `web::Json<T>`.
pub struct ValidatedJson<T>(pub T);

/// Query parameters that passed both deserialisation and validator checks.
pub struct ValidatedQuery<T>(pub T);

impl<T> ValidatedQuery<T> {
    /// Consume the wrapper and return the validated query value.
    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<T> FromRequest for ValidatedQuery<T>
where
    T: DeserializeOwned + Validate + 'static,
{
    type Error = ApiError;
    type Future = std::future::Ready<Result<Self, ApiError>>;

    fn from_request(req: &HttpRequest, _payload: &mut actix_web::dev::Payload) -> Self::Future {
        std::future::ready(
            web::Query::<T>::from_query(req.query_string())
                .map(|query| query.into_inner())
                .map_err(|error| ApiError::malformed(error.to_string()))
                .and_then(|value| {
                    value.validate().map_err(ApiError::from)?;
                    Ok(ValidatedQuery(value))
                }),
        )
    }
}

impl<T> ValidatedJson<T> {
    /// Consume the wrapper and return the validated value.
    pub fn into_inner(self) -> T {
        self.0
    }
}

impl<T> FromRequest for ValidatedJson<T>
where
    T: DeserializeOwned + Validate + 'static,
{
    type Error = ApiError;
    type Future = Pin<Box<dyn Future<Output = Result<Self, ApiError>>>>;

    fn from_request(req: &HttpRequest, payload: &mut actix_web::dev::Payload) -> Self::Future {
        let json = web::Json::<T>::from_request(req, payload);
        Box::pin(async move {
            let value = match json.await {
                Ok(j) => j.into_inner(),
                Err(e) => {
                    tracing::debug!("request body parse error: {e}");
                    return Err(ApiError::malformed(e.to_string()));
                }
            };
            value.validate().map_err(ApiError::from)?;
            Ok(ValidatedJson(value))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::{test, web, App, HttpResponse};
    use serde::Deserialize;
    use validator::Validate;

    #[derive(Debug, Deserialize, Validate)]
    struct Demo {
        #[validate(length(min = 3))]
        name: String,
    }

    async fn echo(body: ValidatedJson<Demo>) -> HttpResponse {
        HttpResponse::Ok().body(body.into_inner().name)
    }

    async fn echo_query(query: ValidatedQuery<Demo>) -> HttpResponse {
        HttpResponse::Ok().body(query.into_inner().name)
    }

    #[actix_web::test]
    async fn valid_body_extracts() {
        let app = test::init_service(App::new().route("/", web::post().to(echo))).await;
        let req = test::TestRequest::post()
            .uri("/")
            .set_json(serde_json::json!({ "name": "abc" }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
    }

    #[actix_web::test]
    async fn invalid_body_is_422_with_fields() {
        let app = test::init_service(App::new().route("/", web::post().to(echo))).await;
        let req = test::TestRequest::post()
            .uri("/")
            .set_json(serde_json::json!({ "name": "a" }))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 422);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["code"], "request.validation");
        assert!(body["fields"][0]["field"] == "name");
    }

    #[actix_web::test]
    async fn malformed_json_is_400() {
        let app = test::init_service(App::new().route("/", web::post().to(echo))).await;
        let req = test::TestRequest::post()
            .uri("/")
            .insert_header(("content-type", "application/json"))
            .set_payload("{ not json ")
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 400);
    }

    #[actix_web::test]
    async fn invalid_query_is_422() {
        let app = test::init_service(App::new().route("/", web::get().to(echo_query))).await;
        let req = test::TestRequest::get().uri("/?name=a").to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 422);
    }
}

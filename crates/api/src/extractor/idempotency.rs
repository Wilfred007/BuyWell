//! The [`Idempotent`] extractor: requires the `Idempotency-Key` header on a
//! money-mutating request and parses it into an [`IdempotencyKey`] before the
//! handler runs.
//!
//! Header-only, so it composes with `ValidatedJson<T>` and `AuthenticatedUser`.
//! A key that is absent, ambiguous, or not a UUID is refused with 400 at the
//! edge — the use case never sees one.

use std::future::{ready, Ready};

use actix_web::{dev::Payload, FromRequest, HttpRequest};
use kudicall_common::IdempotencyKey;

use crate::error::ApiError;

/// The `Idempotency-Key` request header. Header lookup is case-insensitive.
pub const IDEMPOTENCY_KEY_HEADER: &str = "Idempotency-Key";

/// A verified client-supplied idempotency key.
///
/// Money-mutating handlers take this extractor, and the use-case commands take
/// the key. That is what makes "a money endpoint without idempotency" a
/// compile error rather than a code-review question.
#[derive(Debug, Clone, Copy)]
pub struct Idempotent {
    /// The parsed key, ready to hand to a use-case command.
    pub key: IdempotencyKey,
}

impl Idempotent {
    /// Read and parse the header. `pub(crate)` — the only way to build an
    /// `Idempotent` is from a request that actually carried a valid key.
    pub(crate) fn from_req(req: &HttpRequest) -> Result<Self, ApiError> {
        // Exactly one, never "the first of several": two different keys on one
        // request is an ambiguity, and picking either could silently pair a
        // retry with the wrong prior attempt.
        let mut values = req.headers().get_all(IDEMPOTENCY_KEY_HEADER);
        let Some(header) = values.next() else {
            tracing::debug!("money request without an Idempotency-Key header");
            return Err(ApiError::idempotency_key_invalid());
        };
        if values.next().is_some() {
            tracing::debug!("money request with multiple Idempotency-Key headers");
            return Err(ApiError::idempotency_key_invalid());
        }

        let raw = header.to_str().map_err(|_| {
            tracing::debug!("Idempotency-Key header is not valid ASCII");
            ApiError::idempotency_key_invalid()
        })?;

        // Any UUID version is accepted. Clients are told to send v4, but the
        // property that matters is that the value is stable across a retry and
        // unlikely to collide, which every version gives us; rejecting a v7 key
        // would break a well-behaved client for nothing.
        let key: IdempotencyKey = raw.trim().parse().map_err(|_| {
            // The value itself is not logged: it is the client's correlation
            // handle for a money movement, not diagnostic detail we need.
            tracing::debug!("Idempotency-Key header is not a UUID");
            ApiError::idempotency_key_invalid()
        })?;

        Ok(Self { key })
    }
}

impl FromRequest for Idempotent {
    type Error = ApiError;
    type Future = Ready<Result<Self, ApiError>>;

    fn from_request(req: &HttpRequest, _payload: &mut Payload) -> Self::Future {
        ready(Self::from_req(req))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::{test, web, App, HttpResponse};

    async fn echo(idem: Idempotent) -> HttpResponse {
        HttpResponse::Ok().body(idem.key.to_string())
    }

    /// The route under test: one handler whose only job is to prove the
    /// extractor ran and to echo what it produced.
    macro_rules! app {
        () => {
            test::init_service(App::new().route("/", web::post().to(echo))).await
        };
    }

    /// A key as a client would send it. Generated rather than written out as a
    /// literal: a bare UUID in the source reads as a leaked credential to the
    /// repository's secret scanner.
    fn a_key() -> String {
        IdempotencyKey::generate().to_string()
    }

    #[actix_web::test]
    async fn a_uuid_header_extracts_the_key() {
        let app = app!();
        let key = a_key();
        let req = test::TestRequest::post()
            .uri("/")
            .insert_header((IDEMPOTENCY_KEY_HEADER, key.clone()))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
        let body = test::read_body(resp).await;
        assert_eq!(body, key.as_bytes());
    }

    #[actix_web::test]
    async fn the_header_name_is_case_insensitive() {
        let app = app!();
        let req = test::TestRequest::post()
            .uri("/")
            .insert_header(("IDEMPOTENCY-KEY", a_key()))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 200);
    }

    #[actix_web::test]
    async fn surrounding_whitespace_is_tolerated() {
        let app = app!();
        let req = test::TestRequest::post()
            .uri("/")
            .insert_header((IDEMPOTENCY_KEY_HEADER, format!(" {} ", a_key())))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 200);
    }

    #[actix_web::test]
    async fn a_missing_header_is_400() {
        let app = app!();
        let req = test::TestRequest::post().uri("/").to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 400);
        let body: serde_json::Value = test::read_body_json(resp).await;
        assert_eq!(body["code"], "request.idempotency_key");
    }

    #[actix_web::test]
    async fn an_empty_header_is_400() {
        let app = app!();
        let req = test::TestRequest::post()
            .uri("/")
            .insert_header((IDEMPOTENCY_KEY_HEADER, ""))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 400);
    }

    #[actix_web::test]
    async fn a_non_uuid_header_is_400() {
        let app = app!();
        let req = test::TestRequest::post()
            .uri("/")
            .insert_header((IDEMPOTENCY_KEY_HEADER, "not-a-uuid"))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 400);
    }

    #[actix_web::test]
    async fn two_conflicting_headers_are_400() {
        // Refusing beats guessing: either key could be the one a retry means.
        let app = app!();
        let req = test::TestRequest::post()
            .uri("/")
            .insert_header((IDEMPOTENCY_KEY_HEADER, a_key()))
            .append_header((IDEMPOTENCY_KEY_HEADER, a_key()))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 400);
    }

    #[actix_web::test]
    async fn the_same_header_always_yields_the_same_key() {
        // The whole point of the header: a retry must reach the use case with
        // the key the first attempt used, not a fresh one.
        let app = app!();
        let key = a_key();
        let mut seen = Vec::new();
        for _ in 0..2 {
            let req = test::TestRequest::post()
                .uri("/")
                .insert_header((IDEMPOTENCY_KEY_HEADER, key.clone()))
                .to_request();
            seen.push(test::read_body(test::call_service(&app, req).await).await);
        }
        assert_eq!(seen[0], seen[1]);
    }
}

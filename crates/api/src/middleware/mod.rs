//! HTTP middleware: authentication, rate limiting, correlation IDs, and request logging.

use actix_web::body::MessageBody;
use actix_web::dev::{forward_ready, Service, ServiceRequest, ServiceResponse, Transform};
use actix_web::http::header::{HeaderName, HeaderValue};
use actix_web::Error;
use std::future::{ready, Future, Ready};
use std::pin::Pin;
use std::rc::Rc;
use tracing::Instrument;

const REQUEST_ID_HEADER: &str = "x-request-id";

/// Gives every request a correlation id and attaches it to that request's
/// tracing span, so every log line emitted while handling the request —
/// including from `app`/`infra` calls to Termii, Paystack, Monnify, and
/// LiveKit — carries the same id. Reuses the caller's
/// `X-Request-Id` header when present (so an id from an upstream proxy or
/// mobile client survives end to end), otherwise mints a UUID v4. Echoes
/// the id back on the response header either way.
///
/// This is independent of [`crate::error::ApiError`]'s own `request_id`
/// field, which a client quotes when reporting a problem; unifying the two
/// would mean threading this id through every error-conversion call site
/// and is left as follow-up, not silently assumed done.
pub struct CorrelationId;

impl<S, B> Transform<S, ServiceRequest> for CorrelationId
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = Error> + 'static,
    S::Future: 'static,
    B: MessageBody + 'static,
{
    type Response = ServiceResponse<B>;
    type Error = Error;
    type Transform = CorrelationIdMiddleware<S>;
    type InitError = ();
    type Future = Ready<Result<Self::Transform, Self::InitError>>;

    fn new_transform(&self, service: S) -> Self::Future {
        ready(Ok(CorrelationIdMiddleware {
            service: Rc::new(service),
        }))
    }
}

pub struct CorrelationIdMiddleware<S> {
    service: Rc<S>,
}

impl<S, B> Service<ServiceRequest> for CorrelationIdMiddleware<S>
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = Error> + 'static,
    S::Future: 'static,
    B: MessageBody + 'static,
{
    type Response = ServiceResponse<B>;
    type Error = Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>>>>;

    forward_ready!(service);

    fn call(&self, req: ServiceRequest) -> Self::Future {
        let request_id = req
            .headers()
            .get(REQUEST_ID_HEADER)
            .and_then(|v| v.to_str().ok())
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());

        let span = tracing::info_span!(
            "http_request",
            request_id = %request_id,
            method = %req.method(),
            path = %req.path(),
        );

        let service = self.service.clone();
        let fut = async move {
            let mut res = service.call(req).await?;
            if let Ok(value) = HeaderValue::from_str(&request_id) {
                res.headers_mut()
                    .insert(HeaderName::from_static("x-request-id"), value);
            }
            Ok(res)
        }
        .instrument(span);

        Box::pin(fut)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use actix_web::{test, web, App, HttpResponse};

    async fn ok_handler() -> HttpResponse {
        HttpResponse::Ok().finish()
    }

    #[actix_web::test]
    async fn a_request_without_the_header_gets_a_generated_id_echoed_back() {
        let app = test::init_service(
            App::new()
                .wrap(CorrelationId)
                .route("/x", web::get().to(ok_handler)),
        )
        .await;
        let req = test::TestRequest::get().uri("/x").to_request();
        let resp = test::call_service(&app, req).await;
        let id = resp
            .headers()
            .get(REQUEST_ID_HEADER)
            .expect("x-request-id header present")
            .to_str()
            .unwrap();
        assert!(uuid::Uuid::parse_str(id).is_ok());
    }

    #[actix_web::test]
    async fn a_request_with_the_header_gets_the_same_id_echoed_back() {
        let app = test::init_service(
            App::new()
                .wrap(CorrelationId)
                .route("/x", web::get().to(ok_handler)),
        )
        .await;
        let sent = "caller-supplied-id-123";
        let req = test::TestRequest::get()
            .uri("/x")
            .insert_header((REQUEST_ID_HEADER, sent))
            .to_request();
        let resp = test::call_service(&app, req).await;
        let id = resp
            .headers()
            .get(REQUEST_ID_HEADER)
            .expect("x-request-id header present")
            .to_str()
            .unwrap();
        assert_eq!(id, sent);
    }
}

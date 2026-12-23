//! The [`AuthenticatedUser`] extractor: verifies the `Authorization: Bearer`
//! access token and yields the trusted principal. Header-only (never touches the
//! request body, so it composes with `ValidatedJson<T>`). Stateless — it does no
//! session lookup (access revocation is eventual; slice-B decision #4). Missing,
//! malformed, or unverifiable tokens all yield a uniform 401.

use std::future::{ready, Ready};
use std::sync::Arc;

use actix_web::http::header::AUTHORIZATION;
use actix_web::{dev::Payload, web, FromRequest, HttpRequest};
use kudicall_common::UserId;
use kudicall_domain::identity::{AccessTokenVerifier, UserRole};

use crate::error::ApiError;

/// The authenticated principal for a request: the user id and coarse role, as
/// asserted by a verified access token.
#[derive(Debug, Clone)]
pub struct AuthenticatedUser {
    /// The authenticated user's id.
    pub user_id: UserId,
    /// The user's coarse role.
    pub role: UserRole,
}

impl AuthenticatedUser {
    /// Verify the request's bearer token and build the principal. Shared by this
    /// extractor and the `Authorized<P>` gate. `pub(crate)` — never a public
    /// constructor path.
    pub(crate) fn from_req(req: &HttpRequest) -> Result<Self, ApiError> {
        let header = req
            .headers()
            .get(AUTHORIZATION)
            .ok_or_else(ApiError::unauthenticated)?;
        let value = header.to_str().map_err(|_| ApiError::unauthenticated())?;
        let token = value
            .strip_prefix("Bearer ")
            .ok_or_else(ApiError::unauthenticated)?;

        // The verifier is injected by the composition root. Its absence is a
        // server misconfiguration (500), not a client auth failure.
        let verifier = req
            .app_data::<web::Data<Arc<dyn AccessTokenVerifier>>>()
            .ok_or_else(ApiError::internal)?;

        let verified = verifier
            .verify(token)
            .map_err(|_| ApiError::unauthenticated())?;
        Ok(AuthenticatedUser {
            user_id: verified.user_id,
            role: verified.role,
        })
    }
}

impl FromRequest for AuthenticatedUser {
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
    use kudicall_common::UserId;
    use kudicall_domain::error::DomainError;
    use kudicall_domain::identity::{AccessTokenVerifier, UserRole, VerifiedAccess};
    use std::sync::Arc;

    struct FakeVerifier;
    impl AccessTokenVerifier for FakeVerifier {
        fn verify(&self, token: &str) -> Result<VerifiedAccess, DomainError> {
            if token == "good" {
                Ok(VerifiedAccess {
                    user_id: UserId::generate(),
                    role: UserRole::Buyer,
                })
            } else {
                Err(DomainError::InvalidAccessToken)
            }
        }
    }

    fn verifier() -> web::Data<Arc<dyn AccessTokenVerifier>> {
        web::Data::new(Arc::new(FakeVerifier) as Arc<dyn AccessTokenVerifier>)
    }

    async fn whoami(actor: AuthenticatedUser) -> HttpResponse {
        HttpResponse::Ok().body(actor.role.as_str().to_string())
    }

    #[actix_web::test]
    async fn valid_bearer_token_extracts_the_user() {
        let app = test::init_service(
            App::new()
                .app_data(verifier())
                .route("/", web::get().to(whoami)),
        )
        .await;
        let req = test::TestRequest::get()
            .uri("/")
            .insert_header(("Authorization", "Bearer good"))
            .to_request();
        let resp = test::call_service(&app, req).await;
        assert_eq!(resp.status(), 200);
    }

    #[actix_web::test]
    async fn missing_header_is_401() {
        let app = test::init_service(
            App::new()
                .app_data(verifier())
                .route("/", web::get().to(whoami)),
        )
        .await;
        let req = test::TestRequest::get().uri("/").to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 401);
    }

    #[actix_web::test]
    async fn wrong_scheme_is_401() {
        let app = test::init_service(
            App::new()
                .app_data(verifier())
                .route("/", web::get().to(whoami)),
        )
        .await;
        let req = test::TestRequest::get()
            .uri("/")
            .insert_header(("Authorization", "Basic good"))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 401);
    }

    #[actix_web::test]
    async fn invalid_token_is_401() {
        let app = test::init_service(
            App::new()
                .app_data(verifier())
                .route("/", web::get().to(whoami)),
        )
        .await;
        let req = test::TestRequest::get()
            .uri("/")
            .insert_header(("Authorization", "Bearer nope"))
            .to_request();
        assert_eq!(test::call_service(&app, req).await.status(), 401);
    }
}

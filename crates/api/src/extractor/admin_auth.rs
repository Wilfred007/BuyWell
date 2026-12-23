//! The [`AuthenticatedAdmin`] extractor: verifies the `Authorization: Bearer`
//! admin access token and yields the trusted admin principal, including the
//! admin's role. The admin twin of
//! [`AuthenticatedUser`](crate::extractor::AuthenticatedUser), kept separate so
//! the user path is untouched (parallel admin stack). Header-only (composes with
//! `ValidatedJson<T>`); stateless. Missing, malformed, non-admin, or
//! unverifiable tokens all yield a uniform 401. The role is what
//! [`AdminAuthorized<P>`](crate::authz::AdminAuthorized) checks against a
//! required permission — this extractor only authenticates.

use std::future::{ready, Ready};
use std::sync::Arc;

use actix_web::http::header::AUTHORIZATION;
use actix_web::{dev::Payload, web, FromRequest, HttpRequest};
use kudicall_common::AdminId;
use kudicall_domain::identity::{AdminAccessTokenVerifier, AdminRole};

use crate::error::ApiError;

/// The authenticated admin principal for a request: the admin id and role
/// asserted by a verified admin access token (`role == "admin"`).
#[derive(Debug, Clone)]
pub struct AuthenticatedAdmin {
    /// The authenticated admin's id.
    pub admin_id: AdminId,
    /// The admin's privilege level, as asserted by the verified token.
    pub role: AdminRole,
}

impl AuthenticatedAdmin {
    /// Verify the request's bearer token as an admin token and build the
    /// principal. Shared by this extractor and the `AdminAuthorized<P>` gate.
    /// `pub(crate)` — never a public constructor path.
    pub(crate) fn from_req(req: &HttpRequest) -> Result<Self, ApiError> {
        let header = req
            .headers()
            .get(AUTHORIZATION)
            .ok_or_else(ApiError::unauthenticated)?;
        let value = header.to_str().map_err(|_| ApiError::unauthenticated())?;
        let token = value
            .strip_prefix("Bearer ")
            .ok_or_else(ApiError::unauthenticated)?;

        // The admin verifier is injected by the composition root. Its absence is
        // a server misconfiguration (500), not a client auth failure.
        let verifier = req
            .app_data::<web::Data<Arc<dyn AdminAccessTokenVerifier>>>()
            .ok_or_else(ApiError::internal)?;

        let verified = verifier
            .verify(token)
            .map_err(|_| ApiError::unauthenticated())?;
        Ok(AuthenticatedAdmin {
            admin_id: verified.admin_id,
            role: verified.role,
        })
    }
}

impl FromRequest for AuthenticatedAdmin {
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
    use kudicall_common::AdminId;
    use kudicall_domain::error::DomainError;
    use kudicall_domain::identity::{AdminAccessTokenVerifier, AdminRole, VerifiedAdminAccess};
    use std::sync::Arc;

    struct FakeAdminVerifier {
        admin_id: AdminId,
    }
    impl AdminAccessTokenVerifier for FakeAdminVerifier {
        fn verify(&self, token: &str) -> Result<VerifiedAdminAccess, DomainError> {
            if token == "admin-good" {
                Ok(VerifiedAdminAccess {
                    admin_id: self.admin_id,
                    role: AdminRole::Support,
                })
            } else {
                Err(DomainError::InvalidAccessToken)
            }
        }
    }

    fn verifier(admin_id: AdminId) -> web::Data<Arc<dyn AdminAccessTokenVerifier>> {
        web::Data::new(Arc::new(FakeAdminVerifier { admin_id }) as Arc<dyn AdminAccessTokenVerifier>)
    }

    async fn whoami(actor: AuthenticatedAdmin) -> HttpResponse {
        HttpResponse::Ok().body(actor.admin_id.to_string())
    }

    async fn status(token: Option<&str>) -> u16 {
        let admin_id = AdminId::generate();
        let app = test::init_service(
            App::new()
                .app_data(verifier(admin_id))
                .route("/", web::get().to(whoami)),
        )
        .await;
        let mut req = test::TestRequest::get().uri("/");
        if let Some(t) = token {
            req = req.insert_header(("Authorization", format!("Bearer {t}")));
        }
        test::call_service(&app, req.to_request())
            .await
            .status()
            .as_u16()
    }

    #[actix_web::test]
    async fn a_valid_admin_token_extracts_the_admin() {
        assert_eq!(status(Some("admin-good")).await, 200);
    }

    #[actix_web::test]
    async fn a_missing_token_is_401() {
        assert_eq!(status(None).await, 401);
    }

    #[actix_web::test]
    async fn a_non_admin_or_invalid_token_is_401() {
        // The fake verifier rejects anything but "admin-good" — e.g. a user token.
        assert_eq!(status(Some("some-user-token")).await, 401);
    }
}

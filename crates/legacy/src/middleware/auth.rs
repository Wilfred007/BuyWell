use crate::{
    config::Config, errors::AppError, services::jwt_service::TokenClaims, services::JwtService,
};
use actix_web::{
    dev::{forward_ready, Service, ServiceRequest, ServiceResponse, Transform},
    Error as ActixError, HttpMessage, HttpRequest,
};
use futures::future::{ok, Ready};
use sqlx::PgPool;
use std::{
    future::{ready, Future},
    pin::Pin,
    rc::Rc,
};
use uuid::Uuid;

/// The authenticated identity a verified token resolves to.
pub enum Principal {
    User(Uuid),
    Admin(Uuid),
}

/// Resolve a validated token's claims to a [`Principal`], enforcing the admin
/// gate. `"user"` (legacy) and `"buyer"`/`"seller"` (new-stack, ADR 0005) all
/// resolve to `Principal::User` — the legacy monolith has no buyer/seller
/// distinction of its own. `"admin"` tokens are unaffected by the bridge:
/// both stacks already issue `role == "admin"`. `pub`, not `pub(crate)`, so
/// `tests/jwt_bridge_contract.rs` can exercise it directly as the ADR 0005
/// bridge's cross-crate contract point.
pub fn resolve_principal(claims: &TokenClaims, require_admin: bool) -> Result<Principal, AppError> {
    if require_admin && claims.role != "admin" {
        return Err(AppError::AuthorizationError(
            "Admin access required".to_string(),
        ));
    }

    let sub_id = Uuid::parse_str(&claims.sub)
        .map_err(|_| AppError::AuthenticationError("Invalid token payload".to_string()))?;

    match claims.role.as_str() {
        "user" | "buyer" | "seller" => Ok(Principal::User(sub_id)),
        "admin" => Ok(Principal::Admin(sub_id)),
        _ => Err(AppError::AuthenticationError(
            "Invalid token role".to_string(),
        )),
    }
}

// Define extractable extension types
pub struct AuthenticatedUser {
    pub user_id: Uuid,
}

pub struct AuthenticatedAdmin {
    pub admin_id: Uuid,
}

// Helper function to extract store ID from user token
pub async fn extract_store_id(req: &HttpRequest, db: &PgPool) -> Result<Uuid, AppError> {
    // Check if user is authenticated
    let ext = req.extensions();
    let user = ext.get::<AuthenticatedUser>();

    if user.is_none() {
        return Err(AppError::AuthenticationError(
            "User authentication required".into(),
        ));
    }

    let user_id = user.unwrap().user_id;

    // Look up the actual store owned by this user
    let store = sqlx::query!(
        "SELECT id FROM stores WHERE owner_id = $1 AND status = 'active' LIMIT 1",
        user_id
    )
    .fetch_optional(db)
    .await
    .map_err(|e| AppError::DatabaseError(format!("Failed to query store: {}", e)))?;

    match store {
        Some(store_record) => Ok(store_record.id),
        None => Err(AppError::NotFoundError(
            "No active store found for this user. Please create a store first.".to_string(),
        )),
    }
}

// Authentication middleware for protected routes
#[derive(Clone)]
pub struct Authentication {
    config: Rc<Config>,
    require_admin: bool,
}

impl Authentication {
    pub fn user(config: Config) -> Self {
        Self {
            config: Rc::new(config),
            require_admin: false,
        }
    }

    pub fn admin(config: Config) -> Self {
        Self {
            config: Rc::new(config),
            require_admin: true,
        }
    }
}

impl<S, B> Transform<S, ServiceRequest> for Authentication
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = ActixError> + 'static,
    S::Future: 'static,
    B: 'static,
{
    type Response = ServiceResponse<B>;
    type Error = ActixError;
    type Transform = AuthenticationMiddleware<S>;
    type InitError = ();
    type Future = Ready<Result<Self::Transform, Self::InitError>>;

    fn new_transform(&self, service: S) -> Self::Future {
        ok(AuthenticationMiddleware {
            service,
            config: self.config.clone(),
            require_admin: self.require_admin,
        })
    }
}

pub struct AuthenticationMiddleware<S> {
    service: S,
    config: Rc<Config>,
    require_admin: bool,
}

impl<S, B> Service<ServiceRequest> for AuthenticationMiddleware<S>
where
    S: Service<ServiceRequest, Response = ServiceResponse<B>, Error = ActixError> + 'static,
    S::Future: 'static,
    B: 'static,
{
    type Response = ServiceResponse<B>;
    type Error = ActixError;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>>>>;

    forward_ready!(service);

    fn call(&self, req: ServiceRequest) -> Self::Future {
        let jwt_service = JwtService::new(
            self.config.auth.jwt_secret.clone(),
            self.config.auth.session_duration_hours,
        );
        let require_admin = self.require_admin;

        // Extract Authorization header
        let auth_header = req.headers().get("Authorization");
        let auth_header = match auth_header {
            Some(header) => header.to_str().unwrap_or(""),
            None => "",
        };

        // Check for "Bearer " prefix
        if !auth_header.starts_with("Bearer ") {
            return Box::pin(ready(Err(AppError::AuthenticationError(
                "Missing or invalid Authorization header".to_string(),
            )
            .into())));
        }

        // Extract token
        let token = &auth_header[7..]; // Remove "Bearer " prefix

        // Validate token
        let result = jwt_service.validate_token(token);
        if let Err(err) = result {
            return Box::pin(ready(Err(err.into())));
        }

        let token_data = result.unwrap();
        let claims = token_data.claims;

        let principal = match resolve_principal(&claims, require_admin) {
            Ok(principal) => principal,
            Err(err) => return Box::pin(ready(Err(err.into()))),
        };

        // Add authentication info to request extensions
        match principal {
            Principal::User(user_id) => {
                req.extensions_mut().insert(AuthenticatedUser { user_id });
            }
            Principal::Admin(admin_id) => {
                req.extensions_mut().insert(AuthenticatedAdmin { admin_id });
            }
        }

        let fut = self.service.call(req);
        Box::pin(async move { fut.await })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn claims(sub: &str, role: &str) -> TokenClaims {
        TokenClaims {
            sub: sub.to_string(),
            role: role.to_string(),
            iat: 1_700_000_000,
            exp: 1_700_003_600,
        }
    }

    const SUB: &str = "b6b6c1a2-3f0a-4e3c-9c1a-1e2d3c4b5a69";

    #[test]
    fn legacy_user_role_resolves_to_user_principal() {
        let result = resolve_principal(&claims(SUB, "user"), false);
        assert!(matches!(result, Ok(Principal::User(id)) if id.to_string() == SUB));
    }

    #[test]
    fn legacy_admin_role_resolves_to_admin_principal_on_admin_route() {
        let result = resolve_principal(&claims(SUB, "admin"), true);
        assert!(matches!(result, Ok(Principal::Admin(id)) if id.to_string() == SUB));
    }

    #[test]
    fn admin_role_resolves_to_admin_principal_on_a_user_route_too() {
        let result = resolve_principal(&claims(SUB, "admin"), false);
        assert!(matches!(result, Ok(Principal::Admin(id)) if id.to_string() == SUB));
    }

    #[test]
    fn new_stack_buyer_role_resolves_to_user_principal() {
        let result = resolve_principal(&claims(SUB, "buyer"), false);
        assert!(matches!(result, Ok(Principal::User(id)) if id.to_string() == SUB));
    }

    #[test]
    fn new_stack_seller_role_resolves_to_user_principal() {
        let result = resolve_principal(&claims(SUB, "seller"), false);
        assert!(matches!(result, Ok(Principal::User(id)) if id.to_string() == SUB));
    }

    #[test]
    fn buyer_role_is_rejected_on_an_admin_route() {
        let result = resolve_principal(&claims(SUB, "buyer"), true);
        assert!(
            matches!(result, Err(AppError::AuthorizationError(msg)) if msg == "Admin access required")
        );
    }

    #[test]
    fn unknown_role_is_rejected() {
        let result = resolve_principal(&claims(SUB, "bogus"), false);
        assert!(
            matches!(result, Err(AppError::AuthenticationError(msg)) if msg == "Invalid token role")
        );
    }

    #[test]
    fn unparseable_subject_is_rejected() {
        let result = resolve_principal(&claims("not-a-uuid", "user"), false);
        assert!(
            matches!(result, Err(AppError::AuthenticationError(msg)) if msg == "Invalid token payload")
        );
    }
}

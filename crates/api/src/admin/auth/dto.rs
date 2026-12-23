//! Request/response DTOs for the admin email+password+OTP auth endpoints.
//! Money-free. Every field carries a doc comment and a realistic example;
//! conversions to/from the use-case commands/results live here (blocks
//! mass-assignment, OWASP API3). The `password`/`otp` fields are never logged.

use actix_web::body::BoxBody;
use actix_web::{HttpRequest, HttpResponse, Responder};
use kudicall_app::identity::admin_login::AdminLoginCommand;
use kudicall_app::identity::admin_logout::AdminLogoutCommand;
use kudicall_app::identity::admin_refresh_session::{
    AdminRefreshSessionCommand, AdminRefreshSessionResult,
};
use kudicall_app::identity::admin_verify_otp::{AdminVerifyOtpCommand, AdminVerifyOtpResult};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;
use validator::Validate;

/// Step 1 of admin sign-in: submit email + password to be emailed an OTP.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct AdminLoginRequest {
    /// The admin's email address.
    #[schema(example = "admin@kudicall.com")]
    #[validate(length(min = 3, max = 254))]
    pub email: String,
    /// The admin's password. Verified as submitted — never strength-checked
    /// here, so a wrong password is indistinguishable from an unknown account.
    #[schema(example = "correct horse battery staple")]
    #[validate(length(min = 1, max = 128))]
    pub password: String,
}

/// The uniform step-1 response. Deliberately says nothing about whether the
/// email exists or the password matched (no account/stage enumeration).
#[derive(Debug, Serialize, ToSchema)]
pub struct AdminLoginResponse {
    /// A fixed, non-committal message.
    #[schema(example = "If those credentials are valid, a verification code has been sent.")]
    pub message: String,
}

/// Step 2 of admin sign-in: submit the emailed OTP to receive tokens.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct AdminVerifyRequest {
    /// The admin's email address (must match step 1).
    #[schema(example = "admin@kudicall.com")]
    #[validate(length(min = 3, max = 254))]
    pub email: String,
    /// The six-digit code delivered by email.
    #[schema(example = "424242")]
    #[validate(length(equal = 6))]
    pub otp: String,
}

/// The authenticated admin (minimal).
#[derive(Debug, Serialize, ToSchema)]
pub struct AdminDto {
    /// The admin's unique id.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    /// The admin's email address.
    #[schema(example = "admin@kudicall.com")]
    pub email: String,
}

/// A successful admin verification: the access + refresh pair plus the admin.
#[derive(Debug, Serialize, ToSchema)]
pub struct AdminTokenResponse {
    /// The signed admin access token (a JWT, `role=admin`).
    pub access_token: String,
    /// The token scheme; always `"Bearer"`.
    #[schema(example = "Bearer")]
    pub token_type: String,
    /// Seconds until the access token expires.
    #[schema(example = 900)]
    pub expires_in_secs: i64,
    /// The refresh token — store securely; exchange it in a later admin slice.
    pub refresh_token: String,
    /// Seconds until the refresh token's idle expiry.
    #[schema(example = 2592000)]
    pub refresh_expires_in_secs: i64,
    /// The authenticated admin.
    pub admin: AdminDto,
}

impl AdminLoginResponse {
    /// The one fixed step-1 message. Building it here keeps the exact wording in
    /// one place so it stays uniform across every credential outcome.
    pub fn accepted() -> Self {
        Self {
            message: "If those credentials are valid, a verification code has been sent."
                .to_string(),
        }
    }
}

impl Responder for AdminLoginResponse {
    type Body = BoxBody;

    /// Step 1 responds **202 Accepted**: the OTP has been queued for delivery,
    /// not yet verified. Returning a concrete Responder (not a bare
    /// `HttpResponse`) keeps the handler signature typed.
    fn respond_to(self, _req: &HttpRequest) -> HttpResponse<Self::Body> {
        HttpResponse::Accepted().json(self)
    }
}

impl From<AdminLoginRequest> for AdminLoginCommand {
    fn from(req: AdminLoginRequest) -> Self {
        AdminLoginCommand {
            email: req.email,
            password: req.password,
        }
    }
}

impl From<AdminVerifyRequest> for AdminVerifyOtpCommand {
    fn from(req: AdminVerifyRequest) -> Self {
        AdminVerifyOtpCommand {
            email: req.email,
            code: req.otp,
        }
    }
}

impl From<AdminVerifyOtpResult> for AdminTokenResponse {
    fn from(result: AdminVerifyOtpResult) -> Self {
        AdminTokenResponse {
            access_token: result.access_token.token,
            token_type: "Bearer".to_string(),
            expires_in_secs: result.expires_in_secs,
            refresh_token: result.refresh_token.expose().to_string(),
            refresh_expires_in_secs: result.refresh_expires_in_secs,
            admin: AdminDto {
                id: result.admin.id.to_string(),
                email: result.admin.email.into_string(),
            },
        }
    }
}

/// Exchange an admin refresh token for a new token pair.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct AdminRefreshRequest {
    /// The opaque refresh token issued at verify or at the previous refresh.
    #[schema(example = "b7c1f0a2e4d9…")]
    #[validate(length(min = 1, max = 512))]
    pub refresh_token: String,
}

/// A rotated admin access + refresh pair.
#[derive(Debug, Serialize, ToSchema)]
pub struct AdminTokenPairResponse {
    /// The newly signed admin access token (a JWT, `role=admin`).
    pub access_token: String,
    /// The token scheme; always `"Bearer"`.
    #[schema(example = "Bearer")]
    pub token_type: String,
    /// Seconds until the access token expires.
    #[schema(example = 900)]
    pub expires_in_secs: i64,
    /// The rotated refresh token. The one you presented is now dead — replaying
    /// it is treated as theft and revokes the session.
    pub refresh_token: String,
    /// Seconds until the rotated refresh token's idle expiry.
    #[schema(example = 2592000)]
    pub refresh_expires_in_secs: i64,
}

/// Revoke an admin session (or all of them) by its refresh token.
#[derive(Debug, Deserialize, Validate, ToSchema)]
pub struct AdminLogoutRequest {
    /// The opaque refresh token identifying the session.
    #[schema(example = "b7c1f0a2e4d9…")]
    #[validate(length(min = 1, max = 512))]
    pub refresh_token: String,
}

/// The uniform logout acknowledgement. Always `true`: logout is idempotent and
/// deliberately reveals nothing about whether the token was valid.
#[derive(Debug, Serialize, ToSchema)]
pub struct AdminLogoutResponse {
    /// Always `true`.
    #[schema(example = true)]
    pub success: bool,
}

/// The authenticated admin, with the permissions the role grants.
#[derive(Debug, Serialize, ToSchema)]
pub struct AdminMeResponse {
    /// The admin's unique id.
    #[schema(example = "b3f1c2d4-5e6f-7081-92a3-b4c5d6e7f809")]
    pub id: String,
    /// The admin's role.
    #[schema(example = "superadmin")]
    pub role: String,
    /// The permissions the role grants, as stable snake-case labels. Sorted, so
    /// the response is deterministic.
    #[schema(example = json!(["manage_admins", "view_admin_profile"]))]
    pub permissions: Vec<String>,
}

impl From<AdminRefreshRequest> for AdminRefreshSessionCommand {
    fn from(req: AdminRefreshRequest) -> Self {
        AdminRefreshSessionCommand {
            refresh_token: req.refresh_token,
        }
    }
}

impl From<AdminRefreshSessionResult> for AdminTokenPairResponse {
    fn from(result: AdminRefreshSessionResult) -> Self {
        AdminTokenPairResponse {
            access_token: result.access_token.token,
            token_type: "Bearer".to_string(),
            expires_in_secs: result.access_expires_in_secs,
            refresh_token: result.refresh_token.expose().to_string(),
            refresh_expires_in_secs: result.refresh_expires_in_secs,
        }
    }
}

impl From<AdminLogoutRequest> for AdminLogoutCommand {
    fn from(req: AdminLogoutRequest) -> Self {
        AdminLogoutCommand {
            refresh_token: req.refresh_token,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn login_request_maps_to_the_command() {
        let cmd: AdminLoginCommand = AdminLoginRequest {
            email: "admin@kudicall.com".into(),
            password: "correcthorse1".into(),
        }
        .into();
        assert_eq!(cmd.email, "admin@kudicall.com");
        assert_eq!(cmd.password, "correcthorse1");
    }

    #[test]
    fn verify_request_maps_otp_to_the_command_code() {
        let cmd: AdminVerifyOtpCommand = AdminVerifyRequest {
            email: "admin@kudicall.com".into(),
            otp: "424242".into(),
        }
        .into();
        assert_eq!(cmd.email, "admin@kudicall.com");
        assert_eq!(cmd.code, "424242");
    }

    #[test]
    fn refresh_request_maps_to_the_command() {
        let cmd: AdminRefreshSessionCommand = AdminRefreshRequest {
            refresh_token: "presented-refresh-token".into(),
        }
        .into();
        assert_eq!(cmd.refresh_token, "presented-refresh-token");
    }

    #[test]
    fn refresh_session_result_maps_to_the_token_pair_response() {
        use chrono::{Duration, TimeZone, Utc};
        use kudicall_domain::identity::{AccessToken, RefreshToken};

        let t0 = Utc.timestamp_opt(1_700_000_000, 0).unwrap();
        let result = AdminRefreshSessionResult {
            access_token: AccessToken::new(
                "jwt.admin.token".to_string(),
                t0 + Duration::minutes(15),
            ),
            refresh_token: RefreshToken::new("rotated-refresh-token"),
            access_expires_in_secs: 900,
            refresh_expires_in_secs: 2_592_000,
        };

        let response: AdminTokenPairResponse = result.into();

        assert_eq!(response.access_token, "jwt.admin.token");
        assert_eq!(response.token_type, "Bearer");
        assert_eq!(response.expires_in_secs, 900);
        assert_eq!(response.refresh_token, "rotated-refresh-token");
        assert_eq!(response.refresh_expires_in_secs, 2_592_000);
    }

    #[test]
    fn logout_request_maps_to_the_command() {
        let cmd: AdminLogoutCommand = AdminLogoutRequest {
            refresh_token: "presented-refresh-token".into(),
        }
        .into();
        assert_eq!(cmd.refresh_token, "presented-refresh-token");
    }
}

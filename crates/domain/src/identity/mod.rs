//! The identity bounded context: phone→OTP passwordless authentication. Pure
//! model — value objects, entities, and their invariants; ports and use cases
//! live in later slices (A1b onward). No I/O.

pub mod entity;
pub mod port;
pub mod service;
pub mod value_object;

pub use entity::admin::{Admin, AdminStatus};
pub use entity::admin_otp_challenge::AdminOtpChallenge;
pub use entity::admin_session::AdminSession;
pub use entity::otp_challenge::OtpChallenge;
pub use entity::pin_state::PinState;
pub use entity::refresh_token_record::RefreshTokenRecord;
pub use entity::session::Session;
pub use entity::user::{User, UserRole, UserStatus};
pub use port::{
    AccessTokenVerifier, AdminAccessTokenVerifier, AdminOtpChallengeRepository, AdminRepository,
    AdminTx, AdminUnitOfWork, EmailOtpSender, IdentityTx, IdentityUnitOfWork,
    OtpChallengeRepository, OtpHasher, OtpSender, PasswordHasher, PinHasher, PinTx, PinUnitOfWork,
    RefreshTokenGenerator, RefreshTokenHasher, TokenIssuer, UserRepository,
};
pub use service::{admin_permissions_for, permissions_for};
pub use value_object::access_token::AccessToken;
pub use value_object::admin_permission::{AdminPermission, AdminPermissionSet};
pub use value_object::admin_role::AdminRole;
pub use value_object::email::Email;
pub use value_object::otp_code::{OtpCode, OtpCodeHash};
pub use value_object::otp_purpose::OtpPurpose;
pub use value_object::password::{PasswordHash, PlaintextPassword};
pub use value_object::permission::{Permission, PermissionSet};
pub use value_object::phone_number::PhoneNumber;
pub use value_object::profile::Profile;
pub use value_object::refresh_token::{RefreshToken, RefreshTokenHash};
pub use value_object::session_revocation_reason::SessionRevocationReason;
pub use value_object::transaction_pin::TransactionPin;
pub use value_object::url::Url;
pub use value_object::verified_access::VerifiedAccess;
pub use value_object::verified_admin_access::VerifiedAdminAccess;

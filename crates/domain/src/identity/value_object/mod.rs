//! Identity value objects: phone number, OTP code and its stored hash, and the
//! challenge purpose. All validate at construction — invalid input cannot form
//! the type.

pub mod access_token;
pub mod admin_permission;
pub mod admin_role;
pub mod email;
pub mod otp_code;
pub mod otp_purpose;
pub mod password;
pub mod permission;
pub mod phone_number;
pub mod profile;
pub mod refresh_token;
pub mod session_revocation_reason;
pub mod transaction_pin;
pub mod url;
pub mod verified_access;
pub mod verified_admin_access;

pub use access_token::AccessToken;
pub use admin_permission::{AdminPermission, AdminPermissionSet};
pub use admin_role::AdminRole;
pub use email::Email;
pub use otp_code::{OtpCode, OtpCodeHash};
pub use otp_purpose::OtpPurpose;
pub use password::{PasswordHash, PlaintextPassword};
pub use permission::{Permission, PermissionSet};
pub use phone_number::PhoneNumber;
pub use profile::Profile;
pub use refresh_token::{RefreshToken, RefreshTokenHash};
pub use session_revocation_reason::SessionRevocationReason;
pub use transaction_pin::TransactionPin;
pub use url::Url;
pub use verified_access::VerifiedAccess;
pub use verified_admin_access::VerifiedAdminAccess;

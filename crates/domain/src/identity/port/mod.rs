//! Identity ports: the traits `app` depends on and `infra` implements — the
//! challenge repository, OTP sender/hasher, token issuer, and the unit-of-work
//! for the atomic verify path. Signatures speak domain types only (§4.3).

pub mod access_token_verifier;
pub mod admin_access_token_verifier;
pub mod admin_otp_challenge_repository;
pub mod admin_repository;
pub mod admin_unit_of_work;
pub mod email_otp_sender;
pub mod otp_challenge_repository;
pub mod otp_hasher;
pub mod otp_sender;
pub mod password_hasher;
pub mod pin_hasher;
pub mod pin_unit_of_work;
pub mod refresh_token_generator;
pub mod refresh_token_hasher;
pub mod token_issuer;
pub mod unit_of_work;
pub mod user_repository;

pub use access_token_verifier::AccessTokenVerifier;
pub use admin_access_token_verifier::AdminAccessTokenVerifier;
pub use admin_otp_challenge_repository::AdminOtpChallengeRepository;
pub use admin_repository::AdminRepository;
pub use admin_unit_of_work::{AdminTx, AdminUnitOfWork};
pub use email_otp_sender::EmailOtpSender;
pub use otp_challenge_repository::OtpChallengeRepository;
pub use otp_hasher::OtpHasher;
pub use otp_sender::OtpSender;
pub use password_hasher::PasswordHasher;
pub use pin_hasher::PinHasher;
pub use pin_unit_of_work::{PinTx, PinUnitOfWork};
pub use refresh_token_generator::RefreshTokenGenerator;
pub use refresh_token_hasher::RefreshTokenHasher;
pub use token_issuer::TokenIssuer;
pub use unit_of_work::{IdentityTx, IdentityUnitOfWork};
pub use user_repository::UserRepository;

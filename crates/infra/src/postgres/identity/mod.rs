//! Postgres adapters for the identity context: the challenge repository and the
//! unit-of-work behind the atomic verify path.

pub mod admin_otp_challenge_repository;
pub mod admin_repository;
pub mod admin_unit_of_work;
pub mod otp_challenge_repository;
pub mod pin_unit_of_work;
pub mod unit_of_work;
pub mod user_repository;

pub use admin_otp_challenge_repository::PgAdminOtpChallengeRepository;
pub use admin_repository::PgAdminRepository;
pub use admin_unit_of_work::PgAdminUnitOfWork;
pub use otp_challenge_repository::PgOtpChallengeRepository;
pub use pin_unit_of_work::PgPinUnitOfWork;
pub use unit_of_work::PgIdentityUnitOfWork;
pub use user_repository::PgUserRepository;

//! The identity application layer: phone→OTP use cases (`RequestOtp`,
//! `VerifyOtp`) and the admin login/session use cases, and their shared
//! policy. Ports are injected as `Arc<dyn Trait>`; the use cases own the
//! transaction boundary via the unit-of-work.

pub mod admin_login;
pub mod admin_logout;
pub mod admin_refresh_session;
pub mod admin_verify_otp;
pub mod get_profile;
pub mod logout;
pub mod pin;
pub mod policy;
pub mod refresh_session;
pub mod request_otp;
pub mod update_profile;
pub mod verify_otp;

#[cfg(test)]
pub mod testing;

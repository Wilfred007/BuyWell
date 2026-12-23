//! The [`EmailOtpSender`] port: delivers a second-factor OTP code to an admin's
//! email. Called only *after* the challenge is committed; a failure is surfaced
//! by the app as a provider-unavailable error.

use crate::error::DomainError;
use crate::identity::{Email, OtpCode};

/// Sends an OTP code to an email address.
#[async_trait::async_trait]
pub trait EmailOtpSender: Send + Sync {
    /// Deliver `code` to `email`. Returns a domain error on a transport
    /// failure; the app maps a send failure to its provider-unavailable case.
    async fn send(&self, email: &Email, code: &OtpCode) -> Result<(), DomainError>;
}

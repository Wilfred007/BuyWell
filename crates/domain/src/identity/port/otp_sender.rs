//! The [`OtpSender`] port: delivers a code to a phone over some transport
//! (SMS). Called only *after* the challenge is committed (§2.1); a failure is
//! surfaced by the app as a provider-unavailable error.

use crate::error::DomainError;
use crate::identity::{OtpCode, PhoneNumber};

/// Sends an OTP code to a phone number.
#[async_trait::async_trait]
pub trait OtpSender: Send + Sync {
    /// Deliver `code` to `phone`. Returns [`DomainError::Storage`] (or another
    /// domain error) on a transport failure; the app maps a send failure to
    /// its own provider-unavailable case.
    async fn send(&self, phone: &PhoneNumber, code: &OtpCode) -> Result<(), DomainError>;
}

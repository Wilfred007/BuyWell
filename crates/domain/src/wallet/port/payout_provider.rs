//! The [`PayoutProvider`] port: send money to a bank account.

use async_trait::async_trait;

use crate::error::DomainError;
use crate::wallet::service::withdrawal::PayoutInstruction;

/// What the provider said about an instruction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayoutAcknowledgement {
    reference: String,
    status: PayoutStatus,
}

impl PayoutAcknowledgement {
    /// Build an acknowledgement from a provider response.
    pub fn new(reference: impl Into<String>, status: PayoutStatus) -> Self {
        Self {
            reference: reference.into(),
            status,
        }
    }

    /// The provider's own reference for this payout. Quoted in support tickets
    /// and matched against later webhooks.
    pub fn reference(&self) -> &str {
        &self.reference
    }

    /// What the provider currently believes.
    pub fn status(&self) -> PayoutStatus {
        self.status
    }
}

/// The provider's view of a payout at acknowledgement time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayoutStatus {
    /// Queued at the provider. **Not settled** — the money has not arrived, and
    /// a later webhook decides. Treating this as success is how a failed payout
    /// gets recorded as delivered.
    Accepted,
    /// Confirmed delivered.
    Settled,
    /// Refused outright. No money moved.
    Rejected,
}

/// Sends payout instructions to Monnify (or whichever provider is configured).
///
/// # Where implementations are called from
///
/// The outbox worker, **after** the database transaction that debited the wallet
/// has committed — never inside it. An HTTP call cannot be
/// rolled back, and holding a row lock across a network round trip exhausts the
/// connection pool under load.
///
/// # Idempotency
///
/// [`PayoutInstruction`] carries our idempotency key, and implementations must
/// send it on **every** attempt, including retries after a timeout. A timeout
/// means we do not know whether the provider acted; without the key, finding out
/// costs a second payout.
#[async_trait]
pub trait PayoutProvider: Send + Sync {
    /// Dispatch one payout instruction.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`] wrapping an adapter or transport failure. A
    /// transport error is **not** proof the payout did not happen — the caller
    /// must retry with the same idempotency key, not compensate blindly.
    async fn dispatch(
        &self,
        instruction: &PayoutInstruction,
    ) -> Result<PayoutAcknowledgement, DomainError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_acknowledgement_keeps_the_reference_and_status() {
        let ack = PayoutAcknowledgement::new("MNFY|20260805|001", PayoutStatus::Accepted);
        assert_eq!(ack.reference(), "MNFY|20260805|001");
        assert_eq!(ack.status(), PayoutStatus::Accepted);
    }

    #[test]
    fn accepted_is_distinct_from_settled() {
        // The distinction the legacy code lost: "the provider took it" is not
        // "the recipient has it".
        assert_ne!(PayoutStatus::Accepted, PayoutStatus::Settled);
    }
}

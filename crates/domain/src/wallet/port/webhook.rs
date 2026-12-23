//! Ports for provider webhooks: reading a signed event, and claiming it once.

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use kudicall_common::Money;

use crate::error::DomainError;

/// A payment provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaymentProvider {
    /// Card and bank-transfer collections.
    Paystack,
    /// Disbursements to bank accounts.
    Monnify,
    /// USDC deposits and payouts on the Stellar network. There is no signed
    /// webhook: the "event" is a payment read from Horizon, and its reference
    /// is `tx_hash:op_index`.
    Stellar,
}

impl PaymentProvider {
    /// The lowercase wire form stored in the `provider` column.
    pub const fn as_str(self) -> &'static str {
        match self {
            PaymentProvider::Paystack => "paystack",
            PaymentProvider::Monnify => "monnify",
            PaymentProvider::Stellar => "stellar",
        }
    }
}

/// What a provider is telling us happened to a collection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChargeEventKind {
    /// The customer paid.
    Succeeded,
    /// The attempt failed. No money moved, and none will for this reference.
    Failed,
    /// Something else the provider sends that we have no interest in. Recorded,
    /// then ignored — an event we do not act on is not an event we pretend did
    /// not arrive.
    Other,
}

/// A verified collection event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChargeEvent {
    /// Who sent it.
    pub provider: PaymentProvider,
    /// **Our** reference, echoed back by the provider.
    pub reference: String,
    /// What happened.
    pub kind: ChargeEventKind,
    /// The provider's raw event name, kept for the audit row.
    pub event_type: String,
    /// The amount the provider says was paid.
    pub amount: Money,
}

/// Verifies and reads a provider's collection webhook.
///
/// Verification and parsing are one operation on purpose: an unverified body is
/// not an event, it is a string a stranger sent. Splitting them invites a caller
/// to parse first and check later, and then to act on what it parsed.
pub trait ChargeWebhookGateway: Send + Sync {
    /// Verify `raw_body` against `signature` and read the event out of it.
    ///
    /// # Errors
    ///
    /// - [`DomainError::InvalidWebhookSignature`] if the signature does not
    ///   verify against the raw bytes. Implementations must compare in constant
    ///   time.
    /// - [`DomainError::MalformedWebhookPayload`] if the body is not the event
    ///   it claims to be.
    fn verify_and_read(&self, raw_body: &[u8], signature: &str)
        -> Result<ChargeEvent, DomainError>;
}

/// What a provider is telling us happened to a disbursement (payout).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PayoutEventKind {
    /// The money arrived at the destination account.
    Succeeded,
    /// The payout did not arrive, and none will for this reference.
    Failed,
    /// Something else the provider sends that we have no interest in. Recorded,
    /// then ignored — an event we do not act on is not an event we pretend did
    /// not arrive.
    Other,
}

/// A verified disbursement event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayoutEvent {
    /// Who sent it.
    pub provider: PaymentProvider,
    /// **Our** idempotency key, echoed back by the provider as its reference on
    /// every attempt (see [`PayoutInstruction`](crate::wallet::service::withdrawal::PayoutInstruction)).
    pub reference: String,
    /// What happened.
    pub kind: PayoutEventKind,
    /// The provider's raw event name, kept for the audit row.
    pub event_type: String,
}

/// Verifies and reads a provider's disbursement webhook.
///
/// Verification and parsing are one operation on purpose: an unverified body is
/// not an event, it is a string a stranger sent. Splitting them invites a caller
/// to parse first and check later, and then to act on what it parsed.
///
/// Deliberately parallel to [`ChargeWebhookGateway`] rather than sharing it: a
/// charge event reports money arriving and carries an amount to credit; a
/// payout event reports the outcome of money the platform already decided to
/// send, and the amount was already fixed at withdrawal time — folding both
/// into one shape would give a payout event a field it has no honest value
/// for.
pub trait PayoutWebhookGateway: Send + Sync {
    /// Verify `raw_body` against `signature` and read the event out of it.
    ///
    /// # Errors
    ///
    /// - [`DomainError::InvalidWebhookSignature`] if the signature does not
    ///   verify against the raw bytes. Implementations must compare in constant
    ///   time.
    /// - [`DomainError::MalformedWebhookPayload`] if the body is not the event
    ///   it claims to be.
    fn verify_and_read(&self, raw_body: &[u8], signature: &str)
        -> Result<PayoutEvent, DomainError>;
}

/// The outcome of trying to claim a webhook event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebhookClaim {
    /// This caller owns the event and must process it.
    Claimed,
    /// Someone already has it. Providers redeliver; this is routine.
    AlreadySeen,
}

/// The audit record of every webhook that has arrived.
///
/// # What this is and is not
///
/// It is an audit trail and a cheap way to skip a redelivery. It is **not** what
/// makes a funding exactly-once — that is the idempotency key derived from the
/// provider's reference, which the ledger enforces with a unique index inside
/// the crediting transaction. A crash between claiming here and crediting there
/// is therefore recoverable: the redelivery re-runs, and the ledger refuses the
/// second credit on its own.
#[async_trait]
pub trait WebhookEventStore: Send + Sync {
    /// Record an arriving event and say whether this caller owns it.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn claim(
        &self,
        provider: PaymentProvider,
        reference: &str,
        event_type: &str,
        payload: &str,
        signature_ok: bool,
        received_at: DateTime<Utc>,
    ) -> Result<WebhookClaim, DomainError>;

    /// Mark an event handled.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn mark_processed(
        &self,
        provider: PaymentProvider,
        reference: &str,
        at: DateTime<Utc>,
    ) -> Result<(), DomainError>;

    /// Record that handling failed, with the reason, so somebody can look.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`].
    async fn mark_failed(
        &self,
        provider: PaymentProvider,
        reference: &str,
        error: &str,
    ) -> Result<(), DomainError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn provider_wire_forms_match_the_check_constraint() {
        assert_eq!(PaymentProvider::Paystack.as_str(), "paystack");
        assert_eq!(PaymentProvider::Monnify.as_str(), "monnify");
    }
}

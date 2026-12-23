//! The [`ChargeProvider`] port: ask a payment provider to collect money from a
//! user, against a reference **we** chose.

use async_trait::async_trait;
use kudicall_common::Money;

use crate::error::DomainError;
use crate::identity::Email;

/// What we ask a provider to set up.
///
/// The reference is ours, not theirs. That is the whole design: a funding
/// intent binds `reference → user → amount` before any money exists, and the
/// provider echoes the same string back on the webhook, which is how a payment
/// finds the right wallet. A provider-generated reference would leave the
/// webhook naming something we never wrote down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChargeRequest {
    /// **Our** reference for this attempt, from the funding intent.
    pub reference: String,
    /// How much to collect.
    pub amount: Money,
    /// Where the provider sends the payer's receipt.
    pub email: Email,
}

/// What the payer needs in order to pay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChargeAuthorization {
    /// A hosted checkout page to open. The usual path for a web client.
    authorization_url: String,
    /// A short-lived code for a provider SDK embedded in the mobile app, which
    /// pays without leaving it.
    access_code: String,
}

impl ChargeAuthorization {
    /// Build an authorization from a provider response.
    pub fn new(authorization_url: impl Into<String>, access_code: impl Into<String>) -> Self {
        Self {
            authorization_url: authorization_url.into(),
            access_code: access_code.into(),
        }
    }

    /// The hosted checkout page.
    pub fn authorization_url(&self) -> &str {
        &self.authorization_url
    }

    /// The SDK access code.
    pub fn access_code(&self) -> &str {
        &self.access_code
    }
}

/// Initiates a collection with Paystack (or whichever provider is configured).
///
/// # Where implementations are called from
///
/// `StartFunding`, **after** the funding intent has been persisted and outside
/// any database transaction. The order matters in one
/// direction only: an intent with no provider transaction is a reference nobody
/// will ever pay against, which expires harmlessly, whereas a provider
/// transaction with no intent is a real payment we cannot attribute to anyone.
///
/// # What implementations must verify
///
/// That the provider echoed back **the reference it was given**. A provider
/// that substitutes its own has silently made the eventual webhook
/// unattributable, and the failure would not surface until somebody's money had
/// already moved.
#[async_trait]
pub trait ChargeProvider: Send + Sync {
    /// Set up a collection and return what the payer needs.
    ///
    /// # Errors
    ///
    /// [`DomainError::Storage`] wrapping a transport failure, a refusal, or a
    /// response that does not carry back our own reference.
    async fn initiate(&self, request: &ChargeRequest) -> Result<ChargeAuthorization, DomainError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_authorization_keeps_both_ways_to_pay() {
        let authorization = ChargeAuthorization::new("https://checkout.example/abc", "acc_123");
        assert_eq!(
            authorization.authorization_url(),
            "https://checkout.example/abc"
        );
        assert_eq!(authorization.access_code(), "acc_123");
    }
}
